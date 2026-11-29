package profile

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestExtractResumesAndDoesNotDuplicateCandidates(t *testing.T) {
	db := storetest.New(t)
	u := httpx.User{ID: storetest.User(t, db)}
	s := service{db: db, queue: work.NewQueue(db), models: ai.NewModels(db, nil, "fixture", "", "", false)}
	req := httptest.NewRequest("POST", "/v1/imports", strings.NewReader(`{"document_ids":[]}`))
	if err := s.startImport(httptest.NewRecorder(), req, u); err != nil {
		t.Fatal(err)
	}
	var task work.Task
	ctx := t.Context()
	if err := db.QueryRow(ctx, `SELECT kind,user_id::text FROM task_queue WHERE user_id=$1`, u.ID).Scan(&task.Kind, &task.UserID); err != nil {
		t.Fatal(err)
	}
	batch := strings.TrimPrefix(task.Kind, "extract:")
	if _, err := db.Exec(ctx, `UPDATE import_batches SET status='extracting' WHERE id=$1`, batch); err != nil {
		t.Fatal(err)
	}
	for range 2 {
		if err := s.extract(ctx, &task); err != nil {
			t.Fatal(err)
		}
		var n int
		var status string
		if err := db.QueryRow(ctx, `SELECT status,(SELECT count(*) FROM import_candidates WHERE batch_id=b.id) FROM import_batches b WHERE id=$1`, batch).Scan(&status, &n); err != nil {
			t.Fatal(err)
		}
		if n != 5 || status != "extracted" {
			t.Fatalf("status=%s candidates=%d", status, n)
		}
	}
}

func TestStartImportRollsBackOnInvalidDocument(t *testing.T) {
	db := storetest.New(t)
	u := httpx.User{ID: storetest.User(t, db)}
	s := service{db: db, queue: work.NewQueue(db)}
	req := httptest.NewRequest("POST", "/v1/imports", strings.NewReader(`{"document_ids":["aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"]}`))
	if err := s.startImport(httptest.NewRecorder(), req, u); err == nil {
		t.Fatal("missing FK accepted")
	}
	var n int
	if err := db.QueryRow(t.Context(), `SELECT (SELECT count(*) FROM import_batches)+(SELECT count(*) FROM task_queue)`).Scan(&n); err != nil || n != 0 {
		t.Fatalf("persisted %d rows; err=%v", n, err)
	}
}

func TestParseCandidates(t *testing.T) {
	cs, err := parseCandidates("prose ```json\n" + `{"candidates":[null,{"kind":"unknown","text":"no"},{"kind":"skill","text":" "},{"kind":"role","text":" Senior Engineer ","role":{"org":"Co","title":5}}]}` + "\n```")
	if err != nil || len(cs) != 1 {
		t.Fatalf("%v, %v", cs, err)
	}
	c := cs[0]
	if c.text != "Senior Engineer" || c.kind != "role" || value(c.role.Org) != "Co" || c.role.Title != nil {
		t.Fatalf("bad candidate: %+v", c)
	}
	for _, reply := range []string{"no json", `{"candidates":null}`, `{broken}`, "}{"} {
		if _, err := parseCandidates(reply); err == nil {
			t.Fatalf("accepted %q", reply)
		}
	}
}
