package main

import (
	"go/ast"
	"go/parser"
	"go/token"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"testing"
	"time"
)

// TestNoHardcodedFutureFixtureDates is a structural guard, not a spot
// check, in the same spirit as TestNoRawLicenseKeyLogging.
//
// Fixtures that mean "active / not yet expired" must be dated relative
// to now (futureTestExpiryRFC3339 and friends in dashboard_api_test.go).
// A hard-coded calendar date silently flips to expired when the
// calendar reaches it: the old New Year fixtures did exactly that and
// pause/renew handlers started refusing seeded subscriptions, and the
// far-future sentinel year used for license keys was the same defect
// on a longer fuse.
//
// The guard scans test sources for date literals (string literals and
// time.Date calls) dated today or later. Past dates are fine: an
// intentionally expired or historical fixture stays past forever.
// Comments are not scanned, so ruling dates in prose do not trip it.
//
// A genuinely fixed input -- parser round-trips, grace arithmetic,
// timezone boundaries, an injected clock seam -- may opt out with a
// "// fixed-date: <reason>" comment on the same line. The reason is
// required, so the escape hatch leaves an audit trail instead of
// becoming a way to silence the check.
func TestNoHardcodedFutureFixtureDates(t *testing.T) {
	now := time.Now().UTC()
	scanner := &fixtureDateScanner{
		t:           t,
		fset:        token.NewFileSet(),
		today:       time.Date(now.Year(), now.Month(), now.Day(), 0, 0, 0, 0, time.UTC),
		dateLiteral: regexp.MustCompile(`([0-9]{4})-([0-9]{2})-([0-9]{2})`),
	}

	if err := filepath.Walk(".", scanner.walk); err != nil {
		t.Fatalf("walk: %v", err)
	}

	sort.Strings(scanner.violations)
	if len(scanner.violations) > 0 {
		t.Errorf("%d hard-coded present/future fixture date(s):\n  %s\n"+
			"Date validity fixtures relative to now (futureTestExpiryRFC3339, "+
			"futureTestDate, beyondCapTestDate, pastTestStartRFC3339), or add "+
			"\"// fixed-date: <reason>\" if the date is a fixed input that "+
			"never means \"still valid\".",
			len(scanner.violations), strings.Join(scanner.violations, "\n  "))
	}
}

// fixtureDateScanner carries the shared state for one run of
// TestNoHardcodedFutureFixtureDates: the file set positions are
// resolved against, the start of today (the earliest date that
// counts as present/future), the date-literal pattern, and the
// violations collected so far.
type fixtureDateScanner struct {
	t           *testing.T
	fset        *token.FileSet
	today       time.Time
	dateLiteral *regexp.Regexp
	violations  []string
}

// walk is the filepath.WalkFunc for the guard: it prunes vendored and
// data directories, ignores non-test sources, and scans each test
// file it reaches.
func (s *fixtureDateScanner) walk(path string, info os.FileInfo, walkErr error) error {
	if walkErr != nil {
		return walkErr
	}
	if info.IsDir() {
		if isFixtureScanSkippedDir(info.Name()) {
			return filepath.SkipDir
		}
		return nil
	}
	if !strings.HasSuffix(path, "_test.go") {
		return nil
	}
	s.scanFile(path)
	return nil
}

func isFixtureScanSkippedDir(name string) bool {
	return name == "node_modules" || name == ".git" || name == "pb_data"
}

// scanFile parses one test source and inspects every node in it.
// Read and parse failures are reported as test errors and scanning
// continues with the next file, so one bad file does not hide
// violations elsewhere.
func (s *fixtureDateScanner) scanFile(path string) {
	src, readErr := os.ReadFile(path)
	if readErr != nil {
		s.t.Errorf("read %s: %v", path, readErr)
		return
	}
	file, parseErr := parser.ParseFile(s.fset, path, src, parser.ParseComments)
	if parseErr != nil {
		s.t.Errorf("parse %s: %v", path, parseErr)
		return
	}
	lines := strings.Split(string(src), "\n")
	ast.Inspect(file, func(n ast.Node) bool {
		s.inspectNode(path, lines, n)
		return true
	})
}

// inspectNode checks the two node shapes that can hard-code a date:
// string literals and literal time.Date calls.
func (s *fixtureDateScanner) inspectNode(path string, lines []string, n ast.Node) {
	switch node := n.(type) {
	case *ast.BasicLit:
		s.inspectStringLiteral(path, lines, node)
	case *ast.CallExpr:
		if date, ok := literalTimeDate(node); ok {
			s.report(path, lines, node, date)
		}
	}
}

// inspectStringLiteral reports every parseable date triple embedded
// in a string literal.
func (s *fixtureDateScanner) inspectStringLiteral(path string, lines []string, node *ast.BasicLit) {
	if node.Kind != token.STRING {
		return
	}
	value, unquoteErr := strconv.Unquote(node.Value)
	if unquoteErr != nil {
		return
	}
	for _, match := range s.dateLiteral.FindAllStringSubmatch(value, -1) {
		// An unparseable triple (a deliberately invalid
		// date, say) is not a validity window.
		if date, parseErr := time.Parse("2006-01-02", match[0]); parseErr == nil {
			s.report(path, lines, node, date)
		}
	}
}

// report records a violation unless the date is in the past or the
// node carries a fixed-date opt-out.
func (s *fixtureDateScanner) report(path string, lines []string, n ast.Node, date time.Time) {
	if date.Before(s.today) || s.optedOut(lines, n) {
		return
	}
	pos := s.fset.Position(n.Pos())
	s.violations = append(s.violations,
		path+":"+strconv.Itoa(pos.Line)+" hard-codes "+date.Format("2006-01-02"))
}

// optedOut reports whether any line the node spans carries a
// fixed-date annotation with a non-empty reason.
func (s *fixtureDateScanner) optedOut(lines []string, n ast.Node) bool {
	start := s.fset.Position(n.Pos()).Line
	end := s.fset.Position(n.End()).Line
	for line := start; line <= end && line-1 < len(lines); line++ {
		text := lines[line-1]
		if idx := strings.Index(text, "fixed-date:"); idx >= 0 &&
			strings.TrimSpace(text[idx+len("fixed-date:"):]) != "" {
			return true
		}
	}
	return false
}

// literalTimeDate extracts the calendar date from a time.Date call
// whose year, month and day are integer literals.
func literalTimeDate(call *ast.CallExpr) (time.Time, bool) {
	selector, ok := call.Fun.(*ast.SelectorExpr)
	if !ok || selector.Sel.Name != "Date" || len(call.Args) < 3 {
		return time.Time{}, false
	}
	pkg, ok := selector.X.(*ast.Ident)
	if !ok || pkg.Name != "time" {
		return time.Time{}, false
	}
	parts := make([]int, 3)
	for i := 0; i < 3; i++ {
		lit, ok := call.Args[i].(*ast.BasicLit)
		if !ok || lit.Kind != token.INT {
			return time.Time{}, false
		}
		value, err := strconv.Atoi(lit.Value)
		if err != nil {
			return time.Time{}, false
		}
		parts[i] = value
	}
	return time.Date(parts[0], time.Month(parts[1]), parts[2], 0, 0, 0, 0, time.UTC), true
}

// TestFixtureDateHelpersAreRelative pins the helpers the guard steers
// fixtures to: each must track now, so none of them can quietly become
// the next hard-coded expiry.
func TestFixtureDateHelpersAreRelative(t *testing.T) {
	now := time.Now().UTC()

	if expiry := futureTestExpiry(); !expiry.After(now) || expiry.After(now.AddDate(2, 0, 0)) {
		t.Errorf("futureTestExpiry() = %v, want within (now, now+2y]", expiry)
	}
	if parsed, err := time.Parse(time.RFC3339, futureTestExpiryRFC3339()); err != nil || !parsed.After(now) {
		t.Errorf("futureTestExpiryRFC3339() = %v, %v; want a future RFC3339 time", parsed, err)
	}
	if parsed, err := time.Parse("2006-01-02", futureTestDate()); err != nil || !parsed.After(now) {
		t.Errorf("futureTestDate() = %v, %v; want a future date", parsed, err)
	}
	// Beyond the admin renew/grant 10-year horizon cap, but not by an
	// unbounded sentinel margin.
	if parsed, err := time.Parse("2006-01-02", beyondCapTestDate()); err != nil ||
		!parsed.After(now.AddDate(10, 0, 0)) || parsed.After(now.AddDate(12, 0, 0)) {
		t.Errorf("beyondCapTestDate() = %v, %v; want within (now+10y, now+12y]", parsed, err)
	}
	if parsed, err := time.Parse(time.RFC3339, pastTestStartRFC3339()); err != nil ||
		!parsed.Before(now) || parsed.Before(now.AddDate(-1, 0, 0)) {
		t.Errorf("pastTestStartRFC3339() = %v, %v; want within [now-1y, now)", parsed, err)
	}
}
