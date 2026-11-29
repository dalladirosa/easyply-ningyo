package contract

import (
	"strings"
	"testing"
)

func TestFeedbackMemory(t *testing.T) {
	t.Parallel()
	u := newUser(t, "feedback")
	other := newUser(t, "feedback-other")
	notes := func() []any {
		return list(call(t, u, "GET", "/v1/feedback/notes", nil).expect(t, 200, "list notes").body, "notes")
	}
	skip := func(title, reason string) {
		app := seedApp(t, u, seedJob(t, u, "url", randHex(t), title, "Co", "https://jobs.example/"+randHex(t), "x"), "evaluated", "")
		call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "skipped", "reason": reason}).expect(t, 204, "skip with a reason")
	}

	first := call(t, u, "GET", "/v1/feedback/notes", nil).expect(t, 200, "empty").body
	if len(list(first, "notes")) != 0 || get(first, "new_signals") != float64(0) || get(first, "distil_after") != float64(5) {
		t.Fatalf("fresh account: %v", first)
	}
	call(t, u, "POST", "/v1/feedback/distil", nil).expect(t, 409, "nothing to learn from")

	// Skip reasons are validated and count as signals; other moves take no reason.
	app := seedApp(t, u, seedJob(t, u, "url", randHex(t), "Staff Engineer", "Co", "https://jobs.example/"+randHex(t), "x"), "evaluated", "")
	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "withdrawn", "reason": "why"}).expect(t, 422, "reason with another status")
	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "skipped", "reason": strings.Repeat("x", 301)}).expect(t, 422, "long reason")
	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "skipped", "reason": "Pay is too low for the seniority"}).expect(t, 204, "skip")
	call(t, u, "PATCH", "/v1/applications/"+app, map[string]any{"status": "skipped"}).expect(t, 204, "skip again changes nothing")
	skip("Support Engineer", "Too much on-call")
	if n := get(call(t, u, "GET", "/v1/feedback/notes", nil).body, "new_signals"); n != float64(2) {
		t.Fatalf("signals after two skips: %v", n)
	}

	// On demand, the agent turns them into pending notes (the fixture model proposes two).
	call(t, u, "POST", "/v1/feedback/distil", nil).expect(t, 202, "distil")
	waitFor(t, "pending notes", func() (bool, any) {
		got := notes()
		return len(got) == 2, got
	})
	got := call(t, u, "GET", "/v1/feedback/notes", nil).body
	if get(got, "new_signals") != float64(0) {
		t.Fatalf("signals not consumed: %v", got)
	}
	for _, n := range list(got, "notes") {
		if str(n, "state") != "pending" {
			t.Fatalf("a distilled note must start pending: %v", n)
		}
	}
	call(t, u, "POST", "/v1/feedback/distil", nil).expect(t, 409, "consumed")

	// Review: edit, approve, reject, delete.
	id := str(list(got, "notes")[0], "id")
	path := "/v1/feedback/notes/" + id
	call(t, u, "PATCH", path, map[string]any{}).expect(t, 422, "nothing to change")
	call(t, u, "PATCH", path, map[string]any{"text": "   "}).expect(t, 422, "blank text")
	call(t, u, "PATCH", path, map[string]any{"text": strings.Repeat("x", 201)}).expect(t, 422, "long text")
	call(t, other, "PATCH", path, map[string]any{"state": "approved"}).expect(t, 404, "foreign note")
	call(t, other, "DELETE", path, nil).expect(t, 404, "foreign delete")
	edited := call(t, u, "PATCH", path, map[string]any{"text": "  Prefers\nremote roles  ", "state": "approved"}).expect(t, 200, "edit and approve").body
	if str(edited, "text") != "Prefers remote roles" || str(edited, "state") != "approved" || str(edited, "id") != id {
		t.Fatalf("edited note: %v", edited)
	}
	second := str(list(got, "notes")[1], "id")
	call(t, u, "PATCH", "/v1/feedback/notes/"+second, map[string]any{"state": "rejected"}).expect(t, 200, "reject")
	if len(notes()) != 2 {
		t.Fatal("rejecting keeps the note, so the agent does not propose it again")
	}
	if len(list(call(t, other, "GET", "/v1/feedback/notes", nil).body, "notes")) != 0 {
		t.Fatal("another user's notes are visible")
	}
	call(t, u, "DELETE", path, nil).expect(t, 204, "delete")
	call(t, u, "DELETE", path, nil).expect(t, 404, "delete twice")
	if len(notes()) != 1 {
		t.Fatalf("notes after delete: %v", notes())
	}
}
