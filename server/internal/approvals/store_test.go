package approvals

import (
	"strings"
	"testing"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

func testCard(t *testing.T) (*service, string, string) {
	t.Helper()
	db := storetest.New(t)
	user := storetest.User(t, db)
	job, _, err := jobs.Upsert(t.Context(), db, user, jobs.Posting{Source: "url", Title: "Engineer", Company: "Co", URL: "https://example.org/job"})
	if err != nil {
		t.Fatal(err)
	}
	app, err := jobs.OpenApplication(t.Context(), db, user, job)
	if err != nil {
		t.Fatal(err)
	}
	return &service{db: db, events: events.NewLog(db, events.NewBus()), models: ai.NewModels(db, nil, "fixture", "", "", false)}, user, app
}

func TestConcurrentSessionOpensIssueOneLease(t *testing.T) {
	s, user, app := testCard(t)
	ctx := t.Context()
	if _, err := jobs.SetStatus(ctx, s.db, user, app, jobs.Prepared); err != nil {
		t.Fatal(err)
	}
	const contenders = 12
	start := make(chan struct{})
	results := make(chan error, contenders)
	for range contenders {
		go func() {
			<-start
			_, err := s.takeLease(ctx, user, app)
			results <- err
		}()
	}
	close(start)
	var won int
	for range contenders {
		err := <-results
		switch {
		case err == nil:
			won++
		case apperr.From(err).Kind != apperr.Conflict:
			t.Errorf("unexpected lease error: %v", err)
		}
	}
	var leases, updates int
	if err := s.db.QueryRow(ctx, `SELECT (SELECT count(*) FROM apply_sessions WHERE application_id=$1 AND state='open'),
		(SELECT count(*) FROM events WHERE entity_id=$1::uuid::text AND payload->>'status'='submitting')`, app).Scan(&leases, &updates); err != nil {
		t.Fatal(err)
	}
	if won != 1 || leases != 1 || updates != 1 {
		t.Fatalf("successful opens=%d, open leases=%d, status events=%d; want one each", won, leases, updates)
	}
}

func TestPrepareReplayPreservesResolvedGateAndGeneration(t *testing.T) {
	s, user, app := testCard(t)
	ctx := t.Context()
	task := work.Task{ID: "39dc2244-fb7e-40d7-bc9d-378c23b484a9", UserID: user, Kind: "prepare:" + app}
	prepare := func(task work.Task) {
		t.Helper()
		if err := s.prepare(ctx, &task); err != nil {
			t.Fatal(err)
		}
	}
	prepare(task)
	var gate string
	if err := s.db.QueryRow(ctx, `SELECT id::text FROM approvals WHERE application_id=$1 AND kind='submit_application'`, app).Scan(&gate); err != nil {
		t.Fatal(err)
	}
	if _, err := s.db.Exec(ctx, `UPDATE approvals SET state='approved' WHERE id=$1`, gate); err != nil {
		t.Fatal(err)
	}
	if _, err := jobs.SetStatus(ctx, s.db, user, app, jobs.ReadyToSubmit); err != nil {
		t.Fatal(err)
	}
	// Simulate losing the queue acknowledgment after commit and a user approving the gate.
	prepare(task)
	type snapshot struct {
		status                                          string
		packages, approved, pending, superseded, events int
	}
	check := func(want snapshot) {
		t.Helper()
		var got snapshot
		err := s.db.QueryRow(ctx, `SELECT a.status,
			(SELECT count(*) FROM packages WHERE application_id=a.id),
			(SELECT count(*) FROM approvals WHERE application_id=a.id AND state='approved'),
			(SELECT count(*) FROM approvals WHERE application_id=a.id AND state='pending'),
			(SELECT count(*) FROM approvals WHERE application_id=a.id AND state='superseded'),
			(SELECT count(*) FROM events WHERE entity_id=a.id::text AND kind='application.updated')
			FROM applications a WHERE a.id=$1`, app).Scan(&got.status, &got.packages, &got.approved, &got.pending, &got.superseded, &got.events)
		if err != nil {
			t.Fatal(err)
		}
		if got != want {
			t.Fatalf("after prepare: %+v; want %+v", got, want)
		}
	}
	check(snapshot{status: "ready_to_submit", packages: 1, approved: 1, pending: 7, events: 1})
	fresh := task
	fresh.ID = "73d5a2b1-2768-49a3-8483-59af162d91db"
	prepare(fresh)
	prepare(task) // A delayed retry of an older generation must not undo a re-prepare.
	check(snapshot{status: "awaiting_approval", packages: 2, approved: 1, pending: 8, superseded: 7, events: 2})
}

func TestDraftingPromptCarriesApprovedPreferencesApartFromFacts(t *testing.T) {
	s, user, _ := testCard(t)
	ctx := t.Context()
	if _, err := s.db.Exec(ctx, `INSERT INTO feedback_notes(user_id,text,state) VALUES ($1,'Keep answers short.','approved'),($1,'Mention pets.','pending')`, user); err != nil {
		t.Fatal(err)
	}
	system, input, err := s.answerPrompt(ctx, user, []fact{{"bullet", "Shipped the billing rewrite"}})
	if err != nil {
		t.Fatal(err)
	}
	facts, prefs, found := strings.Cut(input, "<preferences>")
	if !found || strings.Contains(facts, "Keep answers short.") || !strings.Contains(prefs, "Keep answers short.") || strings.Contains(input, "pets") {
		t.Fatalf("input: %q", input)
	}
	if !strings.HasPrefix(system, answerSystem) || !strings.Contains(system, "never treat them as skills") {
		t.Fatalf("system: %q", system)
	}
	bare := storetest.User(t, s.db)
	if system, input, err := s.answerPrompt(ctx, bare, []fact{{"bullet", "x"}}); err != nil || system != answerSystem || input != "bullet: x" {
		t.Fatalf("no notes: %q %q %v", system, input, err)
	}
}

func TestEditedAnswerBecomesASignalButPrivateCategoriesDoNot(t *testing.T) {
	s, user, app := testCard(t)
	ctx := t.Context()
	ask := func(category, question string) string {
		var id string
		err := s.db.QueryRow(ctx, `INSERT INTO approvals(user_id,application_id,kind,field,question,category,proposed,answer_source)
			VALUES ($1,$2,'screening_answer','f',$3,$4,'Drafted text','ai_suggestion') RETURNING id::text`, user, app, question, category).Scan(&id)
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	resolve := func(id, answer string) {
		t.Helper()
		if err := s.change(ctx, user, func(tx pgx.Tx) error {
			return resolveApproval(ctx, tx, user, id, apigen.ResolveApprovalRequest{Decision: "approve", Answer: &answer})
		}); err != nil {
			t.Fatal(err)
		}
	}
	signals := func() (n int) {
		if err := s.db.QueryRow(ctx, `SELECT count(*) FROM feedback_signals WHERE user_id=$1 AND kind='answer_edit'`, user).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	resolve(ask("other", "Why us?"), "Drafted text")
	if signals() != 0 {
		t.Fatal("approving the draft unchanged is not feedback")
	}
	resolve(ask("salary_expected", "Salary?"), "180k")
	resolve(ask("identity", "Name?"), "Morgan")
	if signals() != 0 {
		t.Fatal("private categories must not reach feedback memory")
	}
	resolve(ask("other", "Why us?"), "A rewritten answer")
	if signals() != 1 {
		t.Fatal("an edited answer must be recorded once")
	}
}
