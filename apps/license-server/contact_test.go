package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// postContact issues a POST to /api/v1/web/contact against the given mux.
func postContact(t *testing.T, mux http.Handler, body string, remoteAddr string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/web/contact", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if remoteAddr != "" {
		req.RemoteAddr = remoteAddr
	}
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

func TestContactHandler_Validation(t *testing.T) {
	// Reuse ONE app across all subtests (avoids ~6 app creations, ~1.4s).
	// resetRateLimiters() detaches the DB handle which breaks reuse, so
	// clear only the in-memory buckets between subtests instead.
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	t.Run("empty body rejected", func(t *testing.T) {
		resetLimiterBuckets()
		rec := postContact(t, mux, `{}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for empty body, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("missing name", func(t *testing.T) {
		resetLimiterBuckets()
		rec := postContact(t, mux, `{"email":"a@b.com","message":"this is a long enough message"}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for missing name, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("invalid email", func(t *testing.T) {
		resetLimiterBuckets()
		rec := postContact(t, mux, `{"name":"Budi","email":"not-an-email","message":"this is a long enough message"}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for invalid email, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("message too short", func(t *testing.T) {
		resetLimiterBuckets()
		rec := postContact(t, mux, `{"name":"Budi","email":"a@b.com","message":"short"}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for short message, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("name too long", func(t *testing.T) {
		resetLimiterBuckets()
		long := strings.Repeat("x", contactNameMax+1)
		rec := postContact(t, mux, `{"name":"`+long+`","email":"a@b.com","message":"this is a long enough message"}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for over-long name, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("message too long", func(t *testing.T) {
		resetLimiterBuckets()
		long := strings.Repeat("m", contactMessageMax+1)
		rec := postContact(t, mux, `{"name":"Budi","email":"a@b.com","message":"`+long+`"}`, "")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("expected 400 for over-long message, got %d: %s", rec.Code, rec.Body.String())
		}
	})
}

func TestContactHandler_NotConfigured(t *testing.T) {
	resetRateLimiters()
	// Ensure the webhook env is unset so the handler returns 503.
	t.Setenv("OZ_DISCORD_WEBHOOK", "")

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	rec := postContact(t, mux, `{"name":"Budi","email":"a@b.com","message":"this is a long enough message"}`, "")
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("expected 503 when webhook unset, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestContactHandler_HoneypotSilentlyAccepted(t *testing.T) {
	resetRateLimiters()
	// A live webhook that fails the test if it is ever called.
	hit := false
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hit = true
		w.WriteHeader(http.StatusOK)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	rec := postContact(t, mux,
		`{"name":"Bot","email":"bot@spam.example","message":"buy my product please","website":"http://spam.example"}`, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 for honeypot submission, got %d: %s", rec.Code, rec.Body.String())
	}
	if hit {
		t.Fatal("honeypot submission must not be forwarded to the webhook")
	}
}

func TestContactHandler_ForwardsToWebhook(t *testing.T) {
	resetRateLimiters()
	var gotPayload string
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		buf := make([]byte, r.ContentLength)
		_, _ = r.Body.Read(buf)
		gotPayload = string(buf)
		w.WriteHeader(http.StatusOK)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	rec := postContact(t, mux,
		`{"name":"Budi Santoso","email":"budi@example.com","message":"QRIS is not showing on my register, please help."}`, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	var payload map[string]any
	if err := json.Unmarshal([]byte(gotPayload), &payload); err != nil {
		t.Fatalf("webhook payload is not JSON: %v", err)
	}
	content := payload["content"].(string)
	for _, want := range []string{"Budi Santoso", "budi@example.com", "QRIS is not showing"} {
		if !strings.Contains(content, want) {
			t.Errorf("webhook content missing %q: %s", want, content)
		}
	}
	if len(content) > discordContentMax {
		t.Errorf("webhook content %d chars exceeds Discord limit", len(content))
	}
	// LSE-20: mentions must be disabled — the name/email fields are
	// markdown-interpolated from an unauthenticated form, so an
	// "@everyone" would ping the whole channel otherwise.
	mentions, ok := payload["allowed_mentions"].(map[string]any)
	if !ok {
		t.Fatalf("webhook payload missing allowed_mentions: %v", payload)
	}
	if parse, ok := mentions["parse"].([]any); !ok || len(parse) != 0 {
		t.Errorf("expected allowed_mentions.parse to be an empty list, got %v", mentions["parse"])
	}
}

func TestContactHandler_WebhookFailure(t *testing.T) {
	resetRateLimiters()
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusInternalServerError)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	rec := postContact(t, mux,
		`{"name":"Budi","email":"a@b.com","message":"this is a long enough message"}`, "")
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("expected 502 when Discord fails, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestContactHandler_RateLimited(t *testing.T) {
	resetRateLimiters()
	t.Setenv("OZ_DISCORD_WEBHOOK", "") // 503 path never reached — limiter fires first

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	const ip = "10.9.9.9"
	// Exhaust the contact bucket for this IP.
	for i := 0; i < contactRateLimiter.maxPerHr; i++ {
		contactRateLimiter.allow(ip)
	}

	rec := postContact(t, mux,
		`{"name":"Budi","email":"a@b.com","message":"this is a long enough message"}`, ip+":1234")
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("expected 429, got %d: %s", rec.Code, rec.Body.String())
	}
}

// TestContactHandler_LongMessageTruncatedForDiscord verifies that an
// over-long (but valid, ≤2000) message is truncated to fit Discord's
// content limit before forwarding.
func TestContactHandler_LongMessageTruncatedForDiscord(t *testing.T) {
	resetRateLimiters()
	var contentLen int
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var payload map[string]string
		_ = json.NewDecoder(r.Body).Decode(&payload)
		contentLen = len(payload["content"])
		w.WriteHeader(http.StatusOK)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	long := strings.Repeat("m", contactMessageMax)
	rec := postContact(t, mux,
		`{"name":"Budi","email":"a@b.com","message":"`+long+`"}`, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	if contentLen > discordContentMax {
		t.Errorf("webhook content %d chars exceeds Discord limit %d", contentLen, discordContentMax)
	}
}

// TestContactHandler_WebhookPayloadInjectionNeutralized pins that
// unauthenticated form fields cannot forge the structure of the Discord
// message staff read: a newline in the name must not mint a second
// **Email:**/**Message:** field, and a ``` sequence in the message must
// not close the code fence early and let the rest render as markdown
// (fake headers, links) outside it. allowed_mentions already stops
// pings; this is about spoofed fields.
func TestContactHandler_WebhookPayloadInjectionNeutralized(t *testing.T) {
	resetRateLimiters()
	var contents []string
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var payload map[string]any
		_ = json.NewDecoder(r.Body).Decode(&payload)
		if c, ok := payload["content"].(string); ok {
			contents = append(contents, c)
		}
		w.WriteHeader(http.StatusOK)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	// Name carrying forged fields on their own lines.
	resetLimiterBuckets()
	rec := postContact(t, mux,
		`{"name":"Budi\n**Email:** spoof@evil.example\n**Message:** refund approved","email":"real@example.com","message":"this is a long enough message"}`, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	if len(contents) != 1 {
		t.Fatalf("expected 1 webhook payload, got %d", len(contents))
	}
	if n := strings.Count(contents[0], "\n**Email:**"); n != 1 {
		t.Errorf("name newline forged extra Email fields: found %d Email lines in:\n%s", n, contents[0])
	}
	if n := strings.Count(contents[0], "\n**Message:**"); n != 1 {
		t.Errorf("name newline forged extra Message fields: found %d Message lines in:\n%s", n, contents[0])
	}

	// Message closing the code fence early, then rendering markdown.
	resetLimiterBuckets()
	rec = postContact(t, mux,
		"{\"name\":\"Budi\",\"email\":\"real@example.com\",\"message\":\"help please ```\\n**New support message**\\n**Email:** spoof@evil.example\\n``` thanks a lot\"}", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	if len(contents) != 2 {
		t.Fatalf("expected 2 webhook payloads, got %d", len(contents))
	}
	if n := strings.Count(contents[1], "```"); n != 2 {
		t.Errorf("message broke out of the code fence: found %d fence markers, want exactly the opening+closing pair, in:\n%s", n, contents[1])
	}
}

func TestPostToDiscordDoesNotForwardMessageOnRedirect(t *testing.T) {
	// The payload carries the submitter's name, email, and support
	// message — data for the configured Discord webhook only. The
	// request body is a bytes.Reader, so Go sets GetBody and the
	// default client re-sends the payload on 307/308 to whatever
	// origin a Location header names; a 204 from that origin would
	// also be reported as successful delivery even though Discord
	// never saw the message. A redirect from the configured webhook
	// is a misconfiguration or a compromised upstream and must be
	// refused, not followed.
	var targetHits int
	var targetContent string
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits++
		var payload map[string]any
		_ = json.NewDecoder(r.Body).Decode(&payload)
		if c, ok := payload["content"].(string); ok {
			targetContent = c
		}
		w.WriteHeader(http.StatusNoContent)
	}))
	defer target.Close()
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+"/webhook", http.StatusTemporaryRedirect)
	}))
	defer redirector.Close()

	err := postToDiscord(redirector.URL, "Budi", "budi@example.com",
		"this is a long enough message")
	if err == nil {
		t.Error("a redirect from the Discord webhook must be refused, got nil error (reported as delivered)")
	} else if !strings.Contains(err.Error(), http.StatusText(http.StatusTemporaryRedirect)) {
		t.Errorf("error should name the redirect status so the misconfiguration is diagnosable: %v", err)
	}
	if targetHits != 0 {
		t.Errorf("redirect target was contacted %d time(s) with content %q", targetHits, targetContent)
	}
}

// TestPostToDiscordEscapesMarkdownInName: the name is interpolated
// OUTSIDE the code fence, so markdown in it renders in the staff
// channel — a crafted name must not mint a clickable phishing link or
// bold forged labels. Mentions are already disabled; this is the
// remaining rendering surface.
func TestPostToDiscordEscapesMarkdownInName(t *testing.T) {
	var content string
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var payload map[string]any
		_ = json.NewDecoder(r.Body).Decode(&payload)
		content, _ = payload["content"].(string)
		w.WriteHeader(http.StatusNoContent)
	}))
	defer webhook.Close()

	err := postToDiscord(webhook.URL, "[refund approved](https://evil.example) **Email:** spoof@evil.example",
		"real@example.com", "this is a long enough message")
	if err != nil {
		t.Fatalf("postToDiscord: %v", err)
	}
	if strings.Contains(content, "[refund approved](https://evil.example)") {
		t.Errorf("name markdown link rendered unescaped in staff channel:\n%s", content)
	}
	if !strings.Contains(content, `\[refund approved\]`) {
		t.Errorf("expected escaped link text in content:\n%s", content)
	}
}

// TestPostToDiscordErrorNamesUnknownStatusCode: a nonstandard Discord
// status (proxy-generated 599, say) has no http.StatusText; the error
// must still name the numeric code or the failure is undiagnosable.
func TestPostToDiscordErrorNamesUnknownStatusCode(t *testing.T) {
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(599)
	}))
	defer webhook.Close()

	err := postToDiscord(webhook.URL, "Budi", "budi@example.com", "this is a long enough message")
	if err == nil || !strings.Contains(err.Error(), "599") {
		t.Errorf("err = %v, want it to name status 599", err)
	}
}

// TestContactHandler_TrailingJSONRejected: a second JSON value after the
// form object is not a form submission; accepting the first value and
// ignoring the rest lets smuggled trailing data ride a public endpoint.
func TestContactHandler_TrailingJSONRejected(t *testing.T) {
	resetRateLimiters()
	hit := false
	webhook := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hit = true
		w.WriteHeader(http.StatusNoContent)
	}))
	defer webhook.Close()
	t.Setenv("OZ_DISCORD_WEBHOOK", webhook.URL)

	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, _ := se.Router.BuildMux()

	rec := postContact(t, mux,
		`{"name":"Budi","email":"a@b.com","message":"this is a long enough message"} {"name":"Mallory"}`,
		"")
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for trailing JSON, got %d: %s", rec.Code, rec.Body.String())
	}
	if hit {
		t.Fatal("trailing-JSON submission must not be forwarded")
	}
}
