package main

// Coverage slice K (smtp_mail.go): the port-0465 implicit-TLS branch and
// the per-command refusal branches of the delivery/probe conversations.

import (
	"bufio"
	"crypto/tls"
	"crypto/x509"
	"net"
	"net/smtp"
	"net/textproto"
	"strings"
	"testing"
	"time"
)

// OZ_SMTP_PORT=0465 used to miss the string-equality implicit-TLS branch
// and take the STARTTLS path against a TLS-from-first-byte relay. Ports
// are canonicalised numerically now: 0465 IS 465, and a malformed port
// is refused before anything is dialled (never a plaintext guess).
func TestNormalizeSMTPPort_CanonicalAndStrict(t *testing.T) {
	for _, tc := range []struct {
		raw      string
		want     string
		implicit bool
		ok       bool
	}{
		{"465", "465", true, true},
		{"0465", "465", true, true},
		{" 0465 ", "465", true, true},
		{"587", "587", false, true},
		{"0587", "587", false, true},
		{"2525", "2525", false, true},
		{"", "", false, false},
		{"abc", "", false, false},
		{"0", "", false, false},
		{"65536", "", false, false},
		{"-465", "", false, false},
		{"+465", "", false, false},
		{"46 5", "", false, false},
		{"465.0", "", false, false},
	} {
		got, implicit, err := normalizeSMTPPort(tc.raw)
		if tc.ok && (err != nil || got != tc.want || implicit != tc.implicit) {
			t.Errorf("normalizeSMTPPort(%q) = %q, %v, %v; want %q, %v, nil",
				tc.raw, got, implicit, err, tc.want, tc.implicit)
		}
		if !tc.ok && err == nil {
			t.Errorf("normalizeSMTPPort(%q) must be refused, got %q", tc.raw, got)
		}
	}
}

func TestSendMailSMTP_LeadingZero465TakesImplicitTLS(t *testing.T) {
	// Nothing listens on 465 in the test environment, so the branch is
	// proven by the error shape: the implicit-TLS dial wraps as
	// "tls.Dial:", the STARTTLS path as "dial:".
	err := sendMailSMTP("127.0.0.1", "0465", "", "", "sender@example.com",
		[]string{"rcpt@example.com"}, []byte("x"))
	if err == nil || !strings.Contains(err.Error(), "tls.Dial") {
		t.Errorf("sendMailSMTP(port 0465): err = %v, want the implicit-TLS dial failure", err)
	}
	if !strings.Contains(err.Error(), "127.0.0.1:465") {
		t.Errorf("the dial must use the canonical port, got %v", err)
	}
	// A malformed port is refused before dialling.
	err = sendMailSMTP("127.0.0.1", "not-a-port", "user", "pass", "sender@example.com",
		[]string{"rcpt@example.com"}, []byte("x"))
	if err == nil || !strings.Contains(err.Error(), "port") {
		t.Errorf("sendMailSMTP(malformed port): err = %v, want a port refusal", err)
	}
}

func TestProbeAndVerifySMTP_LeadingZeroAndMalformedPorts(t *testing.T) {
	// The probe canonicalises too: its unreachable error names :465,
	// never the operator's :0465 spelling.
	err := probeSMTPFrom("127.0.0.1", "0465", "", "", "sender@example.com")
	if err == nil || !strings.Contains(err.Error(), "127.0.0.1:465") {
		t.Errorf("probeSMTPFrom(port 0465): err = %v, want canonical :465 in the error", err)
	}
	if err := probeSMTPFrom("127.0.0.1", "bogus", "", "", "sender@example.com"); err == nil {
		t.Error("probeSMTPFrom must refuse a malformed port")
	}

	// Boot gate: a malformed configured port is a hard config error,
	// not a transient relay hiccup to warn past.
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "bogus")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "verified@example.com")
	if err := verifySMTPConfig(); err == nil ||
		!strings.Contains(err.Error(), "OZ_SMTP_PORT") {
		t.Errorf("verifySMTPConfig(malformed port): err = %v, want a boot refusal naming OZ_SMTP_PORT", err)
	}

	// Unset port defaults to 587; an unreachable relay there is still
	// warn-only (transient), so boot proceeds.
	t.Setenv("OZ_SMTP_PORT", "")
	if err := verifySMTPConfig(); err != nil {
		t.Errorf("verifySMTPConfig(default port, unreachable relay) must warn only, got %v", err)
	}
}

// smtpScript is a canned-reply SMTP server: each command prefix maps to
// the reply line(s) to send; unmapped commands get 250. STARTTLS, when
// advertised, upgrades with cert. greeting overrides the 220 banner.
type smtpScript struct {
	greeting       string
	ehlo           []string
	replies        map[string]string
	cert           *tls.Certificate
	closeAfterData bool // hang up right after the 354, mid-message
}

func runScriptedSMTP(t *testing.T, script smtpScript) (host, port string) {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen: %v", err)
	}
	t.Cleanup(func() { ln.Close() })
	if script.cert != nil {
		leaf, err := x509.ParseCertificate(script.cert.Certificate[0])
		if err != nil {
			t.Fatalf("parse cert: %v", err)
		}
		pool := x509.NewCertPool()
		pool.AddCert(leaf)
		orig := smtpTLSRootCAs
		smtpTLSRootCAs = pool
		t.Cleanup(func() { smtpTLSRootCAs = orig })
	}
	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go serveScriptedSMTP(conn, script)
		}
	}()
	host, port, err = net.SplitHostPort(ln.Addr().String())
	if err != nil {
		t.Fatalf("split: %v", err)
	}
	return host, port
}

func serveScriptedSMTP(conn net.Conn, script smtpScript) {
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(10 * time.Second))
	r := textproto.NewReader(bufio.NewReader(conn))
	w := textproto.NewWriter(bufio.NewWriter(conn))
	if !writeSMTPGreeting(w, script) {
		return
	}
	inData := false
	for {
		line, err := r.ReadLine()
		if err != nil {
			return
		}
		if inData {
			inData = handleSMTPDataLine(w, script, line)
			continue
		}
		verb := strings.Fields(strings.ToUpper(line))[0]
		var done bool
		conn, r, w, inData, done = handleSMTPVerb(conn, r, w, script, verb)
		if done {
			return
		}
	}
}

// smtpScriptReply returns the scripted reply for key, or fallback.
func smtpScriptReply(script smtpScript, key, fallback string) string {
	if reply := script.replies[key]; reply != "" {
		return reply
	}
	return fallback
}

// writeSMTPGreeting sends the banner, reporting whether to keep serving
// (a "-" greeting hangs up instead).
func writeSMTPGreeting(w *textproto.Writer, script smtpScript) bool {
	greeting := script.greeting
	if greeting == "" {
		greeting = "220 localhost ESMTP scripted"
	}
	if greeting == "-" { // hang up instead of greeting
		return false
	}
	return w.PrintfLine("%s", greeting) == nil
}

// handleSMTPDataLine consumes one DATA payload line, reporting whether
// the server is still in DATA mode.
func handleSMTPDataLine(w *textproto.Writer, script smtpScript, line string) bool {
	if line != "." {
		return true
	}
	w.PrintfLine("%s", smtpScriptReply(script, "DATA-END", "250 ok"))
	return false
}

// serveSMTPEhlo answers EHLO/HELO with the scripted capability lines.
func serveSMTPEhlo(w *textproto.Writer, script smtpScript) {
	lines := script.ehlo
	if lines == nil {
		lines = []string{"250-localhost", "250-AUTH PLAIN LOGIN", "250-STARTTLS", "250 OK"}
	}
	for _, l := range lines {
		w.PrintfLine("%s", l)
	}
}

// upgradeSMTPStartTLS answers STARTTLS: a scripted reply refuses the
// upgrade, otherwise the connection is wrapped in TLS. done reports a
// failed handshake (hang up).
func upgradeSMTPStartTLS(conn net.Conn, r *textproto.Reader, w *textproto.Writer, script smtpScript) (net.Conn, *textproto.Reader, *textproto.Writer, bool) {
	if reply, ok := script.replies["STARTTLS"]; ok {
		w.PrintfLine("%s", reply)
		return conn, r, w, false
	}
	w.PrintfLine("220 Go ahead")
	tlsConn := tls.Server(conn, &tls.Config{Certificates: []tls.Certificate{*script.cert}})
	if err := tlsConn.Handshake(); err != nil {
		return conn, r, w, true
	}
	return tlsConn, textproto.NewReader(bufio.NewReader(tlsConn)),
		textproto.NewWriter(bufio.NewWriter(tlsConn)), false
}

// handleSMTPVerb answers one SMTP command verb, returning the (possibly
// TLS-upgraded) connection state, whether DATA mode started, and
// whether to hang up.
func handleSMTPVerb(conn net.Conn, r *textproto.Reader, w *textproto.Writer, script smtpScript, verb string) (net.Conn, *textproto.Reader, *textproto.Writer, bool, bool) {
	switch verb {
	case "EHLO", "HELO":
		serveSMTPEhlo(w, script)
	case "STARTTLS":
		var done bool
		conn, r, w, done = upgradeSMTPStartTLS(conn, r, w, script)
		return conn, r, w, false, done
	case "DATA":
		reply := smtpScriptReply(script, "DATA", "354 go ahead")
		w.PrintfLine("%s", reply)
		if script.closeAfterData {
			return conn, r, w, false, true
		}
		return conn, r, w, strings.HasPrefix(reply, "354"), false
	case "QUIT":
		w.PrintfLine("%s", smtpScriptReply(script, "QUIT", "221 bye"))
		return conn, r, w, false, true
	default:
		// AUTH carries its mechanism: key on "AUTH" so a script can
		// refuse credentials without matching the base64 payload.
		reply := script.replies[verb]
		if reply == "" {
			reply = "250 ok"
			if verb == "AUTH" {
				reply = "235 ok"
			}
		}
		w.PrintfLine("%s", reply)
	}
	return conn, r, w, false, false
}

func TestSendMailSMTP_CommandRefusals(t *testing.T) {
	msg := []byte("From: sender@example.com\r\nSubject: t\r\n\r\nbody\r\n")
	for _, tc := range []struct {
		name    string
		script  smtpScript
		user    string
		wantErr string
	}{
		{
			name:    "auth not advertised but credentials configured",
			script:  smtpScript{ehlo: []string{"250-localhost", "250-STARTTLS", "250 OK"}, cert: testTLSCertPtr(t)},
			user:    "otp-user",
			wantErr: "does not advertise AUTH",
		},
		{
			name:    "auth rejected",
			script:  smtpScript{replies: map[string]string{"AUTH": "535 5.7.8 credentials rejected"}, cert: testTLSCertPtr(t)},
			user:    "otp-user",
			wantErr: "smtp.Auth",
		},
		{
			name:    "mail from rejected",
			script:  smtpScript{replies: map[string]string{"MAIL": "550 5.7.1 sender not verified"}, cert: testTLSCertPtr(t)},
			wantErr: "smtp.Mail",
		},
		{
			name:    "rcpt rejected",
			script:  smtpScript{replies: map[string]string{"RCPT": "550 5.1.1 no such user"}, cert: testTLSCertPtr(t)},
			wantErr: "smtp.Rcpt",
		},
		{
			name:    "data refused",
			script:  smtpScript{replies: map[string]string{"DATA": "554 5.5.0 no data accepted"}, cert: testTLSCertPtr(t)},
			wantErr: "smtp.Data",
		},
		{
			name:    "message rejected after data",
			script:  smtpScript{replies: map[string]string{"DATA-END": "554 5.7.1 message rejected"}, cert: testTLSCertPtr(t)},
			wantErr: "smtp data close",
		},
		{
			name:    "quit refused",
			script:  smtpScript{replies: map[string]string{"QUIT": "421 4.3.0 closing"}, cert: testTLSCertPtr(t)},
			wantErr: "smtp.Quit",
		},
		{
			name:    "starttls refused",
			script:  smtpScript{replies: map[string]string{"STARTTLS": "454 4.7.0 TLS not available"}, cert: testTLSCertPtr(t)},
			wantErr: "starttls",
		},
		{
			name:    "bad greeting",
			script:  smtpScript{greeting: "554 no service here"},
			wantErr: "smtp.NewClient",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			host, port := runScriptedSMTP(t, tc.script)
			err := sendMailSMTP(host, port, tc.user, "otp-pass", "sender@example.com",
				[]string{"rcpt@example.com"}, msg)
			if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
				t.Errorf("err = %v, want it to contain %q", err, tc.wantErr)
			}
		})
	}
}

func TestSendMailSMTP_DialFailure(t *testing.T) {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	addr := ln.Addr().String()
	ln.Close()
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		t.Fatal(err)
	}
	err = sendMailSMTP(host, port, "", "", "sender@example.com",
		[]string{"rcpt@example.com"}, []byte("x"))
	if err == nil || !strings.Contains(err.Error(), "dial:") {
		t.Errorf("closed relay: err = %v, want the dial failure", err)
	}
}

func TestProbeSMTPFrom_Refusals(t *testing.T) {
	for _, tc := range []struct {
		name    string
		script  smtpScript
		user    string
		wantErr string
	}{
		{
			name:    "no starttls advertised",
			script:  smtpScript{ehlo: []string{"250-localhost", "250-AUTH PLAIN", "250 OK"}},
			user:    "otp-user",
			wantErr: "does not advertise STARTTLS",
		},
		{
			name:    "starttls refused",
			script:  smtpScript{replies: map[string]string{"STARTTLS": "454 4.7.0 TLS not available"}, cert: testTLSCertPtr(t)},
			wantErr: "starttls",
		},
		{
			name:    "credentials rejected",
			script:  smtpScript{replies: map[string]string{"AUTH": "535 5.7.8 credentials rejected"}, cert: testTLSCertPtr(t)},
			user:    "otp-user",
			wantErr: "relay rejected credentials",
		},
		{
			name:    "sender rejected",
			script:  smtpScript{replies: map[string]string{"MAIL": "550 5.7.1 sender not verified"}, cert: testTLSCertPtr(t)},
			wantErr: "relay rejected sender",
		},
		{
			name:    "bad greeting",
			script:  smtpScript{greeting: "554 no service here"},
			wantErr: "smtp handshake",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			host, port := runScriptedSMTP(t, tc.script)
			err := probeSMTPFrom(host, port, tc.user, "otp-pass", "sender@example.com")
			if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
				t.Errorf("err = %v, want it to contain %q", err, tc.wantErr)
			}
		})
	}
}

func TestSendMailImplicitTLS_BadGreetingAfterHandshake(t *testing.T) {
	cert := testTLSCert(t)
	// A TLS listener that greets with a refusal: handshake succeeds, the
	// SMTP greeting does not, and delivery must fail before AUTH/MAIL.
	ln, err := tls.Listen("tcp", "127.0.0.1:0", &tls.Config{Certificates: []tls.Certificate{cert}})
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go func(conn net.Conn) {
				defer conn.Close()
				conn.SetDeadline(time.Now().Add(5 * time.Second))
				if tc, ok := conn.(*tls.Conn); ok {
					tc.Handshake()
				}
				conn.Write([]byte("554 no service here\r\n"))
				time.Sleep(100 * time.Millisecond)
			}(conn)
		}
	}()
	host, _, err := net.SplitHostPort(ln.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	leaf, err := x509.ParseCertificate(cert.Certificate[0])
	if err != nil {
		t.Fatal(err)
	}
	pool := x509.NewCertPool()
	pool.AddCert(leaf)
	orig := smtpTLSRootCAs
	smtpTLSRootCAs = pool
	defer func() { smtpTLSRootCAs = orig }()

	auth := smtp.PlainAuth("", "otp-user", "otp-pass", host)
	err = sendMailImplicitTLS(ln.Addr().String(), host, auth, "sender@example.com",
		[]string{"rcpt@example.com"}, []byte("x"))
	if err == nil || !strings.Contains(err.Error(), "smtp.NewClient") {
		t.Errorf("bad greeting over implicit TLS: err = %v, want the NewClient failure", err)
	}
}

func TestSendMailSMTP_DataWriteFailure(t *testing.T) {
	// Relay hangs up after accepting DATA: writing the message body
	// must surface as a delivery error, never a silent success. A body
	// far larger than the socket buffers guarantees the write itself
	// (not just the final close) observes the hangup.
	host, port := runScriptedSMTP(t, smtpScript{
		cert: testTLSCertPtr(t), closeAfterData: true,
	})
	msg := []byte("Subject: big\r\n\r\n" + strings.Repeat("x", 1<<20) + "\r\n")
	err := sendMailSMTP(host, port, "", "", "sender@example.com",
		[]string{"rcpt@example.com"}, msg)
	if err == nil || !strings.Contains(err.Error(), "smtp data") {
		t.Errorf("hangup mid-DATA: err = %v, want a data write/close failure", err)
	}
}

func TestProbeSMTPFrom_AuthNotAdvertisedSkipsAuth(t *testing.T) {
	// Credentials configured but the relay does not advertise AUTH: the
	// probe proceeds to MAIL FROM (the sender check is its job) rather
	// than failing — delivery, by contrast, refuses this shape.
	host, port := runScriptedSMTP(t, smtpScript{
		ehlo: []string{"250-localhost", "250-STARTTLS", "250 OK"},
		cert: testTLSCertPtr(t),
	})
	if err := probeSMTPFrom(host, port, "otp-user", "otp-pass", "sender@example.com"); err != nil {
		t.Errorf("probe without AUTH advertisement: %v, want success via MAIL FROM", err)
	}
}
