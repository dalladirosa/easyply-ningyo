package contract

import "testing"

func TestApprovalDecisionsAndAbandon(t *testing.T) {
	t.Parallel()
	u := newUser(t, "approvals")
	app := seedApp(t, u, seedJob(t, u, "url", randHex(t), "Engineer", "Co", "https://jobs.example/"+randHex(t), "Build things"), "shortlisted", "")
	path := "/v1/applications/" + app
	call(t, u, "POST", path+"/prepare", nil).expect(t, 202, "queue prepare")
	waitStatus(t, u, app, "awaiting_approval")
	pending := func() []any {
		return list(call(t, u, "GET", "/v1/approvals", nil).expect(t, 200, "pending approvals").body, "approvals")
	}
	items := pending()
	first := find(items, "question", "First Name")
	submit := find(items, "kind", "submit_application")
	if first == nil || submit == nil || str(first, "application_id") != app || str(first, "answer_source") != "none" {
		t.Fatalf("unexpected prepare approvals: %v", items)
	}
	resolve := func(id string, body map[string]any, want int) {
		call(t, u, "POST", "/v1/approvals/"+id+"/resolve", body).expect(t, want, "resolve approval")
	}
	id := str(first, "id")
	resolve(id, map[string]any{"decision": "approve", "answer": "Morgan", "save_for_reuse": true}, 204)
	resolve(id, map[string]any{"decision": "skip"}, 404)
	if find(pending(), "id", id) != nil {
		t.Fatal("approved answer still pending")
	}
	for _, item := range items {
		if str(item, "kind") == "screening_answer" && str(item, "id") != id {
			resolve(str(item, "id"), map[string]any{"decision": "skip"}, 204)
		}
	}
	resolve(str(submit, "id"), map[string]any{"decision": "approve"}, 204)
	if items := pending(); len(items) != 0 {
		t.Fatalf("resolved approvals still pending: %v", items)
	}
	session := call(t, u, "POST", path+"/apply-session", nil).expect(t, 200, "open session").body
	closePath := "/v1/apply-sessions/" + str(session, "session_id") + "/abandon"
	call(t, u, "POST", closePath, nil).expect(t, 204, "release lease")
	call(t, u, "POST", closePath, nil).expect(t, 409, "cannot abandon twice")
	waitStatus(t, u, app, "ready_to_submit")
	next := call(t, u, "POST", path+"/apply-session", nil).expect(t, 200, "reopen after abandon").body
	if str(next, "session_id") == str(session, "session_id") {
		t.Fatal("reopen reused the abandoned lease")
	}
	call(t, u, "POST", "/v1/apply-sessions/"+str(next, "session_id")+"/evidence", map[string]any{"kind": "user_reported"}).
		expect(t, 204, "reported submission")
	if d := waitStatus(t, u, app, "unconfirmed"); get(d, "submitted_at") != nil {
		t.Fatalf("manual report stamped a confirmed submission: %v", d)
	}

	call(t, u, "POST", path+"/prepare", nil).expect(t, 202, "prepare using saved answer")
	d := waitStatus(t, u, app, "awaiting_approval")
	answer := find(list(d, "package"), "field", "first_name")
	if str(answer, "value") != "Morgan" || str(answer, "source") != "saved_answer" {
		t.Fatalf("edited answer not reused: %v", answer)
	}
	items = pending()
	submit = find(items, "kind", "submit_application")
	if submit == nil || find(items, "question", "First Name") != nil {
		t.Fatalf("unexpected asks after reuse: %v", items)
	}
	resolve(str(submit, "id"), map[string]any{"decision": "skip_application"}, 204)
	waitStatus(t, u, app, "skipped")
}

func TestApprovalSubmissionEvidenceAndStage(t *testing.T) {
	t.Parallel()
	u, other := newUser(t, "evidence"), newUser(t, "other")
	url := "https://jobs.example/" + randHex(t)
	app := seedApp(t, u, seedJob(t, u, "url", randHex(t), "Engineer", "Co", url, "Build things"), "prepared", "")
	path := "/v1/applications/" + app
	sess := call(t, u, "POST", path+"/apply-session", nil).expect(t, 200, "prepared card can open session").body
	if str(sess, "url") != url {
		t.Fatalf("session URL: %v", sess)
	}
	evidence := "/v1/apply-sessions/" + str(sess, "session_id") + "/evidence"
	body := map[string]any{"kind": "confirmation_page", "matched_text": "Application submitted", "url": url + "/confirmation"}
	call(t, other, "POST", evidence, body).expect(t, 404, "foreign session")
	call(t, u, "POST", evidence, body).expect(t, 204, "confirmation evidence")
	call(t, u, "POST", evidence, body).expect(t, 409, "lease already consumed")
	if d := waitStatus(t, u, app, "submitted"); str(d, "submitted_at") == "" {
		t.Fatalf("confirmation missing submission timestamp: %v", d)
	}
	call(t, u, "PATCH", path, map[string]any{"status": "submitting"}).expect(t, 422, "worker-owned stage")
	call(t, u, "PATCH", path, map[string]any{"status": "interview"}).expect(t, 204, "manual stage")
	waitStatus(t, u, app, "interview")
}
