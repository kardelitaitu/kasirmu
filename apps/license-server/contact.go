package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/mail"
	"os"
	"strings"
	"time"
	"unicode"

	"github.com/pocketbase/pocketbase/core"
)

// Contact form limits — kept in sync with the website's ContactForm.tsx
// (name ≤100, email ≤200, message 10–2000). The server re-validates even
// though the client enforces maxLength, because the endpoint is public.
const (
	contactMaxBodyBytes = 16 * 1024 // generous headroom over the form payload
	contactNameMax      = 100
	contactEmailMax     = 200
	contactMessageMin   = 10
	contactMessageMax   = 2000
	// discordContentMax is Discord's webhook `content` limit (2000 chars);
	// we keep a safety margin below it.
	discordContentMax = 1900
	// contactWebhookTimeout bounds the outgoing Discord call so a slow
	// webhook can't pin a request goroutine forever.
	contactWebhookTimeout = 10 * time.Second
)

// contactRateLimiter limits support-form submissions to 5 per IP per hour.
// It deliberately uses its OWN in-memory-only bucket instead of sharing the
// persisted ipRateLimiter: the contact form is an unauthenticated public
// surface, so a spammer must not be able to drain the license-activation
// budget, and vice versa. It is intentionally NOT persisted to SQLite —
// the persistence table rate_limit_ip_buckets is keyed by IP alone, so two
// limiters sharing it would clobber each other's tokens. A restart resetting
// an in-memory contact bucket is acceptable for a support form.
var contactRateLimiter = &rateLimiter{
	buckets:  make(map[string]*tokenBucket),
	maxPerHr: 5,
}

// handleContact accepts a support message and forwards it to the team's
// Discord channel via the OZ_DISCORD_WEBHOOK URL.
//
// POST /api/v1/web/contact
// Content-Type: application/json
//
//	{
//	  "name": "Budi Santoso",          // required, ≤100 chars
//	  "email": "budi@example.com",     // required, ≤200 chars, valid address
//	  "message": "QRIS is not showing",// required, 10–2000 chars
//	  "website": ""                    // honeypot — if set, silently accepted
//	}
//
// Behaviour:
//   - Rate limited to 5/IP/hour (429), checked BEFORE validation so failed
//     attempts burn the same budget.
//   - The honeypot `website` field, when non-empty, is silently accepted
//     (200) without forwarding — naive bots pass, humans never see it.
//   - OZ_DISCORD_WEBHOOK unset → 503 "not configured" (the site degrades to
//     the mailto fallback). The server still boots without it.
//   - Discord unreachable or non-2xx → 502 (client can show the generic
//     error and retry later).
//
// The webhook URL is read per-request so tests can t.Setenv it and operators
// can correct it with a redeploy; it is never echoed in responses or logs.
func handleContact(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, contactMaxBodyBytes)

		// ── Rate limit: 5 per IP per hour (dedicated bucket) ──
		if !contactRateLimiter.allow(e.RealIP()) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		// ── Decode + validate ──────────────────────────────────
		var req struct {
			Name    string `json:"name"`
			Email   string `json:"email"`
			Message string `json:"message"`
			Website string `json:"website"` // honeypot
		}
		dec := json.NewDecoder(e.Request.Body)
		if err := dec.Decode(&req); err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "invalid JSON body",
			})
		}
		// Exactly one JSON value: trailing data after the form object
		// is not a form submission and must not ride along ignored.
		var trailing any
		if err := dec.Decode(&trailing); err != io.EOF {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "invalid JSON body",
			})
		}

		// Honeypot: pretend success without forwarding.
		if strings.TrimSpace(req.Website) != "" {
			log.Printf("/web/contact: honeypot triggered (message dropped)")
			return e.JSON(http.StatusOK, map[string]any{"status": "sent"})
		}

		name := strings.TrimSpace(req.Name)
		email := strings.TrimSpace(req.Email)
		message := strings.TrimSpace(req.Message)
		if name == "" || len(name) > contactNameMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "name is required and must be at most 100 characters",
			})
		}
		if email == "" || len(email) > contactEmailMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "email is required and must be at most 200 characters",
			})
		}
		addr, err := mail.ParseAddress(email)
		if err != nil || addr.Address != email {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "email must be a valid address",
			})
		}
		if len(message) < contactMessageMin || len(message) > contactMessageMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "message must be between 10 and 2000 characters",
			})
		}

		webhook, webhookOK := validatedDiscordWebhookURL(os.Getenv("OZ_DISCORD_WEBHOOK"))
		if !webhookOK {
			// Unset and invalid take the same 503 path: an env value
			// that is not a Discord webhook URL (env_url.go) must not
			// receive the submitter's name/email/message. The raw
			// value is never logged — a webhook URL is a secret.
			log.Printf("/web/contact: OZ_DISCORD_WEBHOOK not configured or not a valid Discord webhook URL — dropping message from %q", maskEmail(email))
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "contact forwarding is not configured",
			})
		}

		if err := postToDiscord(webhook, name, email, message); err != nil {
			log.Printf("/web/contact: Discord forward failed for %q: %v", maskEmail(email), err)
			return e.JSON(http.StatusBadGateway, map[string]any{
				"error": "could not deliver the message, please try again later",
			})
		}

		log.Printf("/web/contact: forwarded message from %q", maskEmail(email))
		return e.JSON(http.StatusOK, map[string]any{"status": "sent"})
	}
}

// discordInlineField flattens a form field that is interpolated on its
// own "**Label:** value" line of the Discord message. Without this a
// newline in the (unauthenticated) name mints forged **Email:** /
// **Message:** lines above the real ones, and a backtick run can open a
// code span swallowing the fields below. Control characters become
// spaces and backticks become apostrophes; the text itself stays
// readable for staff. Mentions are separately disabled via
// allowed_mentions in postToDiscord.

// discordMarkdownEscaper neutralizes markdown metacharacters in an
// inline field (see discordInlineField).
var discordMarkdownEscaper = strings.NewReplacer(
	`\`, `\\`,
	"`", "'",
	"*", `\*`,
	"_", `\_`,
	"~", `\~`,
	"|", `\|`,
	"[", `\[`,
	"]", `\]`,
	"<", `\<`,
	">", `\>`,
)

func discordInlineField(s string) string {
	// Escape markdown metacharacters as well as flattening controls:
	// the name renders outside the code fence in the staff channel,
	// so an unescaped [text](url) mints a clickable phishing link and
	// ** mints forged bold labels.
	s = discordMarkdownEscaper.Replace(s)
	return strings.Map(func(r rune) rune {
		if unicode.IsControl(r) {
			return ' '
		}
		return r
	}, s)
}

// contactMarshalPayload and contactNewRequest are the fault-injection
// seams for postToDiscord's serialize/request arms: a payload of plain
// strings cannot fail to marshal and a validated webhook URL cannot
// fail request construction, so without seams those error arms are
// unprovable. Production never reassigns them; tests stub them to
// prove the failure propagates (handler 502) instead of sending an
// empty or malformed message.
var (
	contactMarshalPayload = json.Marshal
	contactNewRequest     = http.NewRequest
)

// postToDiscord POSTs the support message to the channel webhook. The message
// body is wrapped in a code block so Discord can't reinterpret user text as
// markdown, and truncated to stay under Discord's content limit.
func postToDiscord(webhook, name, email, message string) error {
	// Re-validate at the send site, not only in the handler: this
	// payload is submitter PII and the webhook URL is the only thing
	// naming its destination.
	validated, ok := validatedDiscordWebhookURL(webhook)
	if !ok {
		return fmt.Errorf("OZ_DISCORD_WEBHOOK is not a valid Discord webhook URL")
	}
	webhook = validated
	name = discordInlineField(name)
	email = discordInlineField(email)
	// A ``` run inside the message would close the code fence early and
	// let the remainder render as markdown (forged headers, links).
	// Separate every backtick with a zero-width space so no run can form;
	// done before truncation so the budget counts the expanded text.
	message = strings.ReplaceAll(message, "`", "`\u200b")

	const header = "**New support message**"
	// Discord content limit is 2000; budget: header + name/email lines + code fence.
	msgBudget := discordContentMax - len(header) - len(name) - len(email) - 64
	if msgBudget < contactMessageMin {
		msgBudget = contactMessageMin
	}
	if len(message) > msgBudget {
		// Rune-safe truncation: byte-slicing could split a multi-byte
		// character and produce invalid UTF-8 in the JSON payload.
		runes := []rune(message)
		if len(runes) > msgBudget {
			runes = runes[:msgBudget]
		}
		message = string(runes)
	}

	content := header + "\n**Name:** " + name + "\n**Email:** " + email +
		"\n**Message:**\n```\n" + message + "\n```"

	// LSE-20: disable all Discord mentions. name/email come from an
	// unauthenticated public form and are interpolated as markdown OUTSIDE
	// the code fence — without allowed_mentions a `@everyone` in the name
	// field pings the whole support channel (webhook mentions are on by
	// default).
	payload, err := contactMarshalPayload(map[string]any{
		"content":          content,
		"username":         "kasir.mu Support",
		"allowed_mentions": map[string]any{"parse": []string{}},
	})
	if err != nil {
		return err
	}

	// Never follow redirects: the payload carries the submitter's name,
	// email, and support message for the configured webhook only, and
	// Go re-sends the body on 307/308 (bytes.Reader sets GetBody) — a
	// redirect would hand that data to whatever origin the Location
	// header names, and a 2xx from there would be reported as delivery
	// Discord never received. The configured webhook is a fixed Discord
	// address; a redirect surfaces below as its 3xx status error.
	client := outboundClient(contactWebhookTimeout)
	req, err := contactNewRequest(http.MethodPost, webhook, bytes.NewReader(payload))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", "kasirmu-license-server/1.0")

	resp, err := client.Do(req)
	if err != nil {
		return err
	}
	defer func() {
		// Drain a bounded prefix so the shared transport can reuse
		// the connection; the body itself is never read for content
		// and an unbounded drain would let a hostile upstream pin
		// the goroutine until the client timeout.
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 64*1024))
		resp.Body.Close()
	}()
	if resp.StatusCode != http.StatusOK && resp.StatusCode != http.StatusNoContent {
		return &webhookStatusError{code: resp.StatusCode}
	}
	return nil
}

// webhookStatusError reports a non-2xx Discord response.
type webhookStatusError struct{ code int }

func (e *webhookStatusError) Error() string {
	// Include the numeric code: a nonstandard status (a proxy's 599)
	// has no StatusText, and "returned " alone is undiagnosable.
	if text := http.StatusText(e.code); text != "" {
		return fmt.Sprintf("discord webhook returned %d %s", e.code, text)
	}
	return fmt.Sprintf("discord webhook returned %d", e.code)
}
