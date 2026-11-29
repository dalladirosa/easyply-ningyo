package sources

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

func TestCompleteBoardFetchArchivesMissingDrafts(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user := httpx.User{ID: storetest.User(t, db)}
	queue := work.NewQueue(db)
	s := New(db, events.NewLog(db, events.NewBus()), queue)
	var mode atomic.Int32
	board := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.RequestURI() != "/v1/boards/figma/jobs?content=true" {
			http.NotFound(w, r)
			return
		}
		switch mode.Load() {
		case 1:
			http.Error(w, "offline", 503)
			return
		case 2:
			fmt.Fprint(w, `{"jobs":[`)
			return
		case 3:
			fmt.Fprint(w, `{"unexpected":true}`)
			return
		case 5:
			fmt.Fprint(w, `{"jobs":[null]}`)
			return
		case 6:
			fmt.Fprint(w, `{"jobs":[{"title":"Product Designer","absolute_url":"https://boards.greenhouse.io/figma/jobs/103"}]}`)
			return
		}
		var posts []map[string]any
		for i, title := range []string{"Staff Design Engineer", "Design Engineer II", "Product Designer"} {
			if mode.Load() == 4 && i < 2 {
				continue
			}
			posts = append(posts, map[string]any{"id": 101 + i, "title": title, "absolute_url": fmt.Sprintf("https://boards.greenhouse.io/figma/jobs/%d", 101+i)})
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"name": "Figma", "jobs": posts})
	}))
	defer board.Close()
	s.GreenhouseBaseURL = board.URL
	invoke := func(fn httpx.AuthedFunc, method, body string, status int) []byte {
		t.Helper()
		r := httptest.NewRequest(method, "/", strings.NewReader(body)).WithContext(ctx)
		w := httptest.NewRecorder()
		if err := fn(w, r, user); err != nil || w.Code != status {
			t.Fatalf("%s: %d %s: %v", method, w.Code, w.Body, err)
		}
		return w.Body.Bytes()
	}
	invoke(s.add, "POST", `{"url":"https://boards.greenhouse.io/figma/jobs/101","roles":[" Design Engineer "],"alert":true}`, 201)
	var resolved apigen.ResolvedSource
	if err := json.Unmarshal(invoke(s.resolve, "POST", `{"url":"https://boards.greenhouse.io/figma/jobs/101"}`, 200), &resolved); err != nil || resolved.Listing != "open" || resolved.Title == nil || *resolved.Title != "Staff Design Engineer" {
		t.Fatalf("resolve: %+v %v", resolved, err)
	}
	run := func() {
		t.Helper()
		id, err := queue.Enqueue(ctx, db, user.ID, "discovery", nil)
		if err != nil {
			t.Fatal(err)
		}
		var task work.Task
		err = db.QueryRow(ctx, `UPDATE task_queue SET status='running' WHERE id=$1 RETURNING id::text,user_id::text,kind,payload`, id).Scan(&task.ID, &task.UserID, &task.Kind, &task.Payload)
		if err != nil {
			t.Fatal(err)
		}
		if err := s.Discover(ctx, &task); err != nil {
			t.Fatal(err)
		}
		if _, err = db.Exec(ctx, `UPDATE task_queue SET status='done' WHERE id=$1`, id); err != nil {
			t.Fatal(err)
		}
	}
	watch := func() apigen.WatchedSource {
		t.Helper()
		var v apigen.Watchlist
		if err := json.Unmarshal(invoke(s.list, "GET", "", 200), &v); err != nil || len(v.Sources) != 1 {
			t.Fatalf("watchlist %+v, err %v", v, err)
		}
		return v.Sources[0]
	}
	run()
	if w := watch(); w.Check == nil || !w.Check.Ok || w.Check.OpenCount != 3 || w.Check.MatchingCount != 2 {
		t.Fatalf("first check: %+v", w.Check)
	}
	for i, status := range []string{"awaiting_approval", "submitting", "shortlisted"} {
		var app string
		err := db.QueryRow(ctx, `UPDATE applications a SET status=$3,package='[]' FROM jobs j WHERE j.id=a.job_id AND a.user_id=$1 AND j.external_id=$2 RETURNING a.id::text`, user.ID, fmt.Sprint(101+i), status).Scan(&app)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := db.Exec(ctx, `INSERT INTO approvals(user_id,application_id,kind) VALUES($1,$2,'screening_answer')`, user.ID, app); err != nil {
			t.Fatal(err)
		}
	}
	for _, failure := range []int32{1, 2, 3, 5} {
		mode.Store(failure)
		run()
		w := watch()
		if len(w.Closed) != 0 || w.Check.Ok || w.Check.FailingSince == nil || w.Check.OpenCount != 3 || w.Check.MatchingCount != 2 {
			t.Fatalf("failure %d closed a role or lost last good counts: %+v, %+v", failure, w, w.Check)
		}
		if failure == 1 && (w.Check.StatusCode == nil || *w.Check.StatusCode != 503) {
			t.Fatalf("wrong HTTP error: %+v", w.Check)
		}
	}
	mode.Store(6)
	run()
	if w := watch(); len(w.Closed) != 0 {
		t.Fatalf("unidentified postings closed known jobs: %+v", w.Closed)
	}
	mode.Store(4)
	run()
	w := watch()
	if len(w.Closed) != 2 || !w.Check.Ok || w.Check.OpenCount != 1 || w.Check.FailingSince != nil {
		t.Fatalf("complete reduced board: %+v, %+v", w, w.Check)
	}
	for _, role := range w.Closed {
		if role.Draft != (role.Title == "Staff Design Engineer") {
			t.Fatalf("draft flag: %+v", role)
		}
	}
	for i, want := range []string{"closed", "submitting", "shortlisted"} {
		var status, state string
		var hasPackage bool
		err := db.QueryRow(ctx, `SELECT a.status,p.state,a.package IS NOT NULL FROM applications a JOIN jobs j ON j.id=a.job_id JOIN approvals p ON p.application_id=a.id WHERE a.user_id=$1 AND j.external_id=$2`, user.ID, fmt.Sprint(101+i)).Scan(&status, &state, &hasPackage)
		if err != nil || status != want || !hasPackage || (state == "superseded") != (i == 0) {
			t.Fatalf("role %d: %s, approval %s, package %t, err %v", 101+i, status, state, hasPackage, err)
		}
	}
}
