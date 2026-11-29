package contract

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"net/textproto"
	"slices"
	"strings"
	"testing"
	"time"
)

// The 12-step journey: preferences, scoring, prepare, approvals, the submit lease,
// evidence, pause, and the event feed that records it all.
func TestJourney(t *testing.T) {
	t.Parallel()
	u := newUser(t, "journey")

	call(t, u, "PUT", "/v1/preferences", map[string]any{
		"roles": []string{"Platform Engineer"}, "salary_min": 150000, "remote": "remote",
	}).expect(t, 204, "put preferences")

	good := seedJob(t, u, "greenhouse", "gh-1", "Platform Engineer", "Acme",
		"https://boards.example/acme/"+randHex(t), "Build and own the platform.")
	seedJob(t, u, "lever", "lv-9", "Barista", "CafeCo", "https://jobs.example/cafe/"+randHex(t), "Pull shots.")
	app := seedApp(t, u, good, "", "")
	enqueue(t, u, "evaluate:"+app)
	waitStatus(t, u, app, "shortlisted")

	snap := call(t, u, "GET", "/v1/snapshot", nil).expect(t, 200, "snapshot").body
	card := find(list(snap, "applications"), "id", app)
	if card == nil || str(card, "status") != "shortlisted" {
		t.Fatalf("snapshot card for %s: %v", app, card)
	}
	detail := call(t, u, "GET", "/v1/applications/"+app, nil).expect(t, 200, "detail").body
	if len(list(detail, "reasons")) == 0 {
		t.Fatalf("fit brief reasons missing: %v", detail)
	}

	call(t, u, "POST", "/v1/applications/"+app+"/prepare", nil).expect(t, 202, "prepare")
	detail = waitStatus(t, u, app, "awaiting_approval")
	approvals := list(detail, "approvals")
	submit := find(approvals, "kind", "submit_application")
	var screening []any
	for _, a := range approvals {
		if str(a, "kind") == "screening_answer" {
			screening = append(screening, a)
		}
	}
	if submit == nil || len(screening) == 0 {
		t.Fatalf("want a submit gate and screening answers: %v", approvals)
	}
	for _, a := range append(screening, submit) {
		call(t, u, "POST", "/v1/approvals/"+str(a, "id")+"/resolve", map[string]any{"decision": "approve"}).
			expect(t, 204, "resolve "+str(a, "id"))
	}
	if s := str(call(t, u, "GET", "/v1/applications/"+app, nil).body, "status"); s != "ready_to_submit" {
		t.Fatalf("after approvals: status %q, want ready_to_submit", s)
	}

	sess := call(t, u, "POST", "/v1/applications/"+app+"/apply-session", nil).expect(t, 200, "apply session").body
	session := str(sess, "session_id")
	call(t, u, "POST", "/v1/applications/"+app+"/apply-session", nil).expect(t, 409, "second apply session")

	call(t, u, "POST", "/v1/apply-sessions/"+session+"/evidence", map[string]any{
		"kind": "confirmation_page", "url": "https://boards.example/confirm", "matched_text": "Application submitted",
	}).expect(t, 204, "evidence")
	if s := str(call(t, u, "GET", "/v1/applications/"+app, nil).body, "status"); s != "submitted" {
		t.Fatalf("after evidence: status %q, want submitted", s)
	}

	call(t, u, "PATCH", "/v1/agent/paused", map[string]any{"paused": true}).expect(t, 200, "pause")
	state := call(t, u, "GET", "/v1/agent/state", nil).expect(t, 200, "agent state").body
	if get(state, "agent", "paused") != true {
		t.Fatalf("agent not paused: %v", state)
	}
	call(t, u, "PATCH", "/v1/agent/paused", map[string]any{"paused": false}).expect(t, 200, "resume")

	want := []string{"application.updated", "approval.resolved"}
	events := replayEvents(t, u, "0", 10*time.Second, func(got []sseEvent) bool {
		return hasKinds(got, want)
	})
	if !hasKinds(events, want) {
		t.Fatalf("event feed lacks %v: %v", want, kinds(events))
	}
}

// One user's applications are invisible to another, through every route that takes an id.
func TestCrossUserIsolation(t *testing.T) {
	t.Parallel()
	owner, other := newUser(t, "owner"), newUser(t, "other")
	app := seedApp(t, owner, seedJob(t, owner, "lever", randHex(t), "Eng", "Co", "https://jobs.example/"+randHex(t), "x"), "", "")

	call(t, other, "GET", "/v1/applications/"+app, nil).expect(t, 404, "foreign detail")
	call(t, other, "PATCH", "/v1/applications/"+app, map[string]any{"status": "offer"}).expect(t, 404, "foreign stage move")
	call(t, other, "POST", "/v1/applications/"+app+"/prepare", nil).expect(t, 404, "foreign prepare")
	if find(list(call(t, other, "GET", "/v1/applications", nil).body, "applications"), "id", app) != nil {
		t.Fatal("foreign application listed")
	}
}

func TestManualStageMove(t *testing.T) {
	t.Parallel()
	u := newUser(t, "mover")
	url := "https://jobs.example/" + randHex(t)
	app := seedApp(t, u, seedJob(t, u, "lever", randHex(t), "Eng", "Co", url, "x"), "submitted", "Ask about equity")

	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "interview"}).expect(t, 204, "move")
	card := find(list(call(t, u, "GET", "/v1/applications", nil).body, "applications"), "id", app)
	timeline := list(card, "timeline")
	if str(card, "status") != "interview" || len(timeline) == 0 || str(timeline[len(timeline)-1], "status") != "interview" {
		t.Fatalf("moved card: %v", card)
	}
	if str(card, "url") != url || str(card, "notes") != "Ask about equity" {
		t.Fatalf("card lost its url or notes: %v", card)
	}
	// The agent's own stages can't be set by hand.
	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "submitting"}).expect(t, 422, "agent-only stage")
}

func TestQuickLog(t *testing.T) {
	t.Parallel()
	u := newUser(t, "logger")
	today := time.Now().UTC()
	url := "https://figma.example/careers/" + randHex(t)
	body := func(company, status string, on time.Time, note any) map[string]any {
		b := map[string]any{
			"company": company, "role": "Senior Product Designer", "status": status,
			"applied_on": on.Format("2006-01-02"), "location": "Remote",
			"compensation": map[string]any{"annual": 190000, "currency": "USD", "detail": nil},
			"url":          nil, "note": note,
		}
		if company == "Figma" {
			b["url"] = url
		}
		return b
	}

	logged := call(t, u, "POST", "/v1/applications", body("Figma", "submitted", today, "Referred by Maya")).expect(t, 201, "log").body
	id := str(logged, "id")
	card := find(list(call(t, u, "GET", "/v1/applications", nil).body, "applications"), "id", id)
	if str(card, "company") != "Figma" || str(card, "status") != "submitted" || str(card, "location") != "Remote" ||
		str(card, "url") != url || str(card, "notes") != "Referred by Maya" {
		t.Fatalf("logged card: %v", card)
	}
	if get(card, "compensation", "annual") != float64(190000) || str(card, "compensation", "currency") != "USD" {
		t.Fatalf("compensation: %v", get(card, "compensation"))
	}

	// Logging the same posting again updates its card and keeps the earlier note.
	again := call(t, u, "POST", "/v1/applications", body("Figma", "interview", today, "Deck attached")).expect(t, 201, "relog").body
	if str(again, "id") != id {
		t.Fatalf("relog made a new card: %v vs %v", again, logged)
	}
	card = find(list(call(t, u, "GET", "/v1/applications", nil).body, "applications"), "id", id)
	if str(card, "status") != "interview" || str(card, "notes") != "Referred by Maya\nDeck attached" {
		t.Fatalf("relogged card: %v", card)
	}

	// A backdated log counts toward its own day's momentum.
	call(t, u, "POST", "/v1/applications", body("Linear", "submitted", today.AddDate(0, 0, -3), nil)).expect(t, 201, "backdated")
	snap := call(t, u, "GET", "/v1/snapshot", nil).expect(t, 200, "snapshot").body
	momentum := list(snap, "pipeline", "momentum")
	n := len(momentum)
	if n < 4 || momentum[n-1] != float64(1) || momentum[n-4] != float64(1) || get(snap, "pipeline", "sent") != float64(2) {
		t.Fatalf("pipeline: %v", get(snap, "pipeline"))
	}

	call(t, u, "POST", "/v1/applications", body("  ", "submitted", today, nil)).expect(t, 422, "blank company")
	call(t, u, "POST", "/v1/applications", body("Vercel", "submitting", today, nil)).expect(t, 422, "agent-only stage")
}

func TestAddJobURLThenNotForMe(t *testing.T) {
	t.Parallel()
	u := newUser(t, "addurl")
	call(t, u, "POST", "/v1/jobs", map[string]any{"url": "linear.app/careers"}).expect(t, 422, "non-http url")

	url := "https://jobs.example/linear/" + randHex(t)
	added := call(t, u, "POST", "/v1/jobs", map[string]any{"url": url, "note": "  Referred by Maya  "}).expect(t, 201, "add").body
	app := str(added, "application")
	if app == "" || str(added, "job") == "" {
		t.Fatalf("add job reply: %v", added)
	}
	if n := str(call(t, u, "GET", "/v1/applications/"+app, nil).body, "notes"); n != "Referred by Maya" {
		t.Fatalf("note %q, want trimmed", n)
	}
	call(t, u, "POST", "/v1/jobs", map[string]any{"url": url + "-2", "note": strings.Repeat("x", 1001)}).expect(t, 422, "long note")

	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "skipped"}).expect(t, 204, "skip")
	if s := str(call(t, u, "GET", "/v1/applications/"+app, nil).body, "status"); s != "skipped" {
		t.Fatalf("status %q, want skipped", s)
	}
}

func TestPrepareModeDraftsNewShortlists(t *testing.T) {
	t.Parallel()
	u := newUser(t, "prepmode")
	call(t, u, "PUT", "/v1/preferences", map[string]any{
		"roles": []string{"Platform Engineer"}, "remote": "remote", "policy": map[string]any{"autonomy": "prepare"},
	}).expect(t, 204, "preferences")
	job := seedJob(t, u, "greenhouse", "pm-"+randHex(t), "Platform Engineer", "Acme",
		"https://boards.example/acme/"+randHex(t), "Build and own the platform.")
	app := seedApp(t, u, job, "", "")
	enqueue(t, u, "evaluate:"+app)
	waitStatus(t, u, app, "awaiting_approval", "prepared")
}

func TestAgentSettingsRoundtrip(t *testing.T) {
	t.Parallel()
	u := newUser(t, "agentcfg")
	v := call(t, u, "GET", "/v1/agent/settings", nil).expect(t, 200, "settings").body
	if len(list(v, "providers")) != 0 || str(v, "default", "provider") != "fixture" {
		t.Fatalf("fresh settings: %v", v)
	}
	call(t, u, "PUT", "/v1/agent/settings", map[string]any{"primary": "commandcode/kimi-k2"}).expect(t, 422, "model on unconnected provider")

	call(t, u, "PUT", "/v1/agent/providers/commandcode", map[string]any{"models": []string{"kimi-k2"}}).expect(t, 422, "first connect needs a key")
	call(t, u, "PUT", "/v1/agent/providers/commandcode", map[string]any{
		"api_key": "cc_secret_abcd1234", "models": []string{"kimi-k2", "glm-4.6"},
	}).expect(t, 204, "connect")
	r := call(t, u, "GET", "/v1/agent/settings", nil)
	p := get(r.body, "providers", 0)
	if str(p, "provider") != "commandcode" || str(p, "key_hint") != "1234" || fmt.Sprint(get(p, "models")) != "[kimi-k2 glm-4.6]" {
		t.Fatalf("provider: %v", p)
	}
	if bytes.Contains(r.raw, []byte("cc_secret")) {
		t.Fatal("the key left the server")
	}

	call(t, u, "PUT", "/v1/agent/settings", map[string]any{
		"primary": "commandcode/kimi-k2", "scout": "commandcode/z-ai/glm-4.6",
		"voice_name": "Direct", "voice_guide": "Lead with numbers.",
	}).expect(t, 204, "choose models")
	v = call(t, u, "GET", "/v1/agent/settings", nil).body
	if str(v, "primary") != "commandcode/kimi-k2" || str(v, "scout") != "commandcode/z-ai/glm-4.6" || str(v, "voice", "guide") != "Lead with numbers." {
		t.Fatalf("chosen settings: %v", v)
	}

	call(t, u, "PUT", "/v1/agent/providers/custom", map[string]any{"base_url": "http://127.0.0.1:11434/v1", "api_key": "x"}).
		expect(t, 422, "private custom endpoint")
	call(t, u, "PUT", "/v1/agent/providers/nope", map[string]any{"api_key": "x"}).expect(t, 422, "unknown provider")

	call(t, u, "DELETE", "/v1/agent/providers/commandcode", nil).expect(t, 204, "disconnect")
	v = call(t, u, "GET", "/v1/agent/settings", nil).body
	if len(list(v, "providers")) != 0 || get(v, "primary") != nil || get(v, "scout") != nil {
		t.Fatalf("after disconnect: %v", v)
	}
}

// The Watchlist reports roles closed this week (flagging archived drafts) and failed checks.
// Closing itself happens inside discovery, which needs live boards; the state it leaves is
// seeded here.
func TestWatchlistReportsClosedRolesAndChecks(t *testing.T) {
	t.Parallel()
	u := newUser(t, "watch")
	call(t, u, "PUT", "/v1/preferences", map[string]any{
		"remote": "remote",
		"policy": map[string]any{"sources": []any{map[string]any{
			"ats": "greenhouse", "token": "figma", "company": "Figma", "roles": []string{"Design Engineer"}, "alert": false,
		}}},
	}).expect(t, 204, "watch figma")

	for _, c := range []struct{ ext, title, status string }{
		{"101", "Staff Design Engineer", "closed"}, {"102", "Design Engineer II", "closed"},
	} {
		job := seedJob(t, u, "greenhouse", c.ext, c.title, "Figma", "https://boards.greenhouse.io/figma/jobs/"+c.ext, "x")
		exec(t, "UPDATE jobs SET board = 'figma', closed_at = now() WHERE id = $1", job)
		app := seedApp(t, u, job, c.status, "")
		if c.ext == "101" {
			exec(t, "UPDATE applications SET package = '[]' WHERE id = $1", app)
		}
	}
	exec(t, `INSERT INTO source_checks (user_id, ats, token, ok, status_code, error, failing_since)
	         VALUES ($1, 'greenhouse', 'figma', false, 404, 'HTTP 404', now())`, u.id)

	v := call(t, u, "GET", "/v1/sources", nil).expect(t, 200, "sources").body
	w := get(v, "sources", 0)
	if str(w, "company") != "Figma" || get(w, "check", "ok") != false || get(w, "check", "status_code") != float64(404) {
		t.Fatalf("watched board: %v", w)
	}
	closed := list(w, "closed")
	draft := find(closed, "title", "Staff Design Engineer")
	if len(closed) != 2 || draft == nil || get(draft, "draft") != true {
		t.Fatalf("closed roles: %v", closed)
	}

	call(t, u, "PATCH", "/v1/sources", map[string]any{
		"ats": "greenhouse", "token": "figma", "alert": true, "roles": []string{" Staff Design Engineer "},
	}).expect(t, 204, "bell + roles")
	v = call(t, u, "GET", "/v1/sources", nil).body
	if get(v, "sources", 0, "alert") != true || fmt.Sprint(get(v, "sources", 0, "roles")) != "[Staff Design Engineer]" {
		t.Fatalf("after patch: %v", get(v, "sources", 0))
	}
	call(t, u, "PATCH", "/v1/sources", map[string]any{"ats": "lever", "token": "nope", "alert": true}).expect(t, 404, "unknown board")
	call(t, u, "POST", "/v1/sources/resolve", map[string]any{"url": "https://example.com/jobs/1"}).expect(t, 422, "non-board link")
}

// Snapshot and SSE agree on the cursor: replay after `seq` returns only later events, in
// order, each framed with its seq as the SSE id.
func TestEventReplayAfterCursor(t *testing.T) {
	t.Parallel()
	u := newUser(t, "events")
	log := func(company string) {
		call(t, u, "POST", "/v1/applications", map[string]any{
			"company": company, "role": "Engineer", "status": "submitted",
			"applied_on": time.Now().UTC().Format("2006-01-02"),
		}).expect(t, 201, "log "+company)
	}
	log("First")
	cursor := get(call(t, u, "GET", "/v1/snapshot", nil).expect(t, 200, "snapshot").body, "seq")
	seq, ok := cursor.(float64)
	if !ok || seq <= 0 {
		t.Fatalf("snapshot seq: %v", cursor)
	}
	log("Second")
	log("Third")

	events := replayEvents(t, u, fmt.Sprint(int64(seq)), 10*time.Second, func(got []sseEvent) bool { return len(got) >= 2 })
	if len(events) < 2 {
		t.Fatalf("replay after %v: %v", seq, events)
	}
	prev := seq
	for _, e := range events {
		s, _ := e.data["seq"].(float64)
		if s <= prev || e.id != fmt.Sprint(int64(s)) || e.data["kind"] == nil {
			t.Fatalf("frame out of order or malformed after %v: id=%s data=%v", prev, e.id, e.data)
		}
		prev = s
	}
}

func TestAuthErrorsAreJSON(t *testing.T) {
	t.Parallel()
	for _, u := range []user{{}, {token: "ci_not_a_token"}} {
		r := call(t, u, "GET", "/v1/snapshot", nil).expect(t, 401, "unauthenticated snapshot")
		if str(r.body, "error", "code") != "unauthorized" || str(r.body, "error", "message") == "" {
			t.Fatalf("401 body: %s", r.raw)
		}
	}
	call(t, user{}, "GET", "/health", nil).expect(t, 200, "health needs no token")
}

// Career Memory: upload, byte-exact download, import through the fixture extractor, and
// sticky deletes — a removed fact never comes back on re-import.
func TestDocumentImportAndStickyDelete(t *testing.T) {
	t.Parallel()
	u := newUser(t, "memory")
	cv := []byte("Jane Doe\nSenior Engineer at Fixture Co 2020-2024\n- Shipped the fixture pipeline\n" + randHex(t))

	up := upload(t, u, "cv.txt", "text/plain", cv).expect(t, 201, "upload").body
	doc := str(up, "document", "id")
	if doc == "" || str(up, "document", "filename") != "cv.txt" {
		t.Fatalf("upload reply: %v", up)
	}
	docs := call(t, u, "GET", "/v1/documents", nil).expect(t, 200, "documents").body
	if find(list(docs, "documents"), "id", doc) == nil {
		t.Fatalf("upload not listed: %v", docs)
	}
	if got := download(t, u, doc); !bytes.Equal(got, cv) {
		t.Fatalf("download differs: %q", got)
	}

	applied := importDoc(t, u, doc)
	if applied <= 0 {
		t.Fatalf("first import applied %v facts", applied)
	}
	facts := list(call(t, u, "GET", "/v1/profile/facts", nil).expect(t, 200, "facts").body, "facts")
	bullet := find(facts, "kind", "bullet")
	if bullet == nil || str(bullet, "source") != "import" {
		t.Fatalf("imported facts: %v", facts)
	}
	id := fmt.Sprint(get(bullet, "id"))
	call(t, u, "DELETE", "/v1/profile/facts/"+id, nil).expect(t, 204, "delete fact")

	importDoc(t, u, doc)
	for _, f := range list(call(t, u, "GET", "/v1/profile/facts", nil).body, "facts") {
		if str(f, "text") == str(bullet, "text") && str(f, "kind") == "bullet" {
			t.Fatalf("deleted fact came back on re-import: %v", f)
		}
	}

	// The story is a `told` fact the client edits in place.
	story := call(t, u, "POST", "/v1/profile/facts", map[string]any{"kind": "told", "text": "first", "source": "story"}).
		expect(t, 201, "create story").body
	sid := fmt.Sprint(get(story, "fact", "id"))
	call(t, u, "PATCH", "/v1/profile/facts/"+sid, map[string]any{"text": "first\nsecond"}).expect(t, 200, "edit story")
	if f := find(list(call(t, u, "GET", "/v1/profile/facts", nil).body, "facts"), "source", "story"); str(f, "text") != "first\nsecond" {
		t.Fatalf("story after edit: %v", f)
	}

	call(t, u, "DELETE", "/v1/documents/"+doc, nil).expect(t, 204, "delete document")
	call(t, u, "DELETE", "/v1/documents/"+doc, nil).expect(t, 404, "delete twice")
}

// importDoc runs one import of `doc` to completion and returns the applied count.
func importDoc(t *testing.T, u user, doc string) float64 {
	t.Helper()
	batch := str(call(t, u, "POST", "/v1/imports", map[string]any{"document_ids": []string{doc}}).expect(t, 202, "start import").body, "import", "id")
	waitFor(t, "import "+batch+" to extract", func() (bool, any) {
		r := call(t, u, "GET", "/v1/imports/"+batch, nil)
		s := str(r.body, "import", "status")
		if s == "failed" {
			t.Fatalf("import failed: %s", r.raw)
		}
		return slices.Contains([]string{"extracted", "reviewed"}, s), s
	})
	applied, _ := get(call(t, u, "POST", "/v1/imports/"+batch+"/apply", nil).expect(t, 200, "apply import").body, "applied").(float64)
	return applied
}

func upload(t *testing.T, u user, name, contentType string, data []byte) response {
	t.Helper()
	var body bytes.Buffer
	w := multipart.NewWriter(&body)
	h := textproto.MIMEHeader{}
	h.Set("Content-Disposition", fmt.Sprintf(`form-data; name="file"; filename=%q`, name))
	h.Set("Content-Type", contentType)
	part, err := w.CreatePart(h)
	if err != nil {
		t.Fatal(err)
	}
	part.Write(data)
	w.Close()
	req, _ := http.NewRequest("POST", baseURL+"/v1/documents", &body)
	req.Header.Set("Authorization", "Bearer "+u.token)
	req.Header.Set("Content-Type", w.FormDataContentType())
	return do(t, req)
}

func download(t *testing.T, u user, doc string) []byte {
	t.Helper()
	req, _ := http.NewRequest("GET", baseURL+"/v1/documents/"+doc, nil)
	req.Header.Set("Authorization", "Bearer "+u.token)
	return do(t, req).expect(t, 200, "download").raw
}

func do(t *testing.T, req *http.Request) response {
	t.Helper()
	resp, err := client.Do(req)
	if err != nil {
		t.Fatalf("%s %s: %v", req.Method, req.URL.Path, err)
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(resp.Body)
	r := response{status: resp.StatusCode, raw: raw}
	_ = json.Unmarshal(raw, &r.body)
	return r
}

func find(items []any, key, want string) any {
	for _, it := range items {
		if str(it, key) == want {
			return it
		}
	}
	return nil
}

func kinds(events []sseEvent) []string {
	out := make([]string, 0, len(events))
	for _, e := range events {
		k, _ := e.data["kind"].(string)
		out = append(out, k)
	}
	return out
}

func hasKinds(events []sseEvent, want []string) bool {
	got := kinds(events)
	for _, w := range want {
		if !slices.Contains(got, w) {
			return false
		}
	}
	return true
}
