package sources

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

func TestFetchJobFillsBoardPostingAndQueuesEvaluationOnce(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user := storetest.User(t, db)
	queue := work.NewQueue(db)
	s := New(db, events.NewLog(db, events.NewBus()), queue)
	const link = "https://jobs.lever.co/acme/100"
	board := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.RequestURI() != "/v0/postings/acme?mode=json" {
			http.NotFound(w, r)
			return
		}
		fmt.Fprint(w, `[{"id":"100","text":"Engineer","hostedUrl":"https://jobs.lever.co/acme/100","descriptionPlain":"Real description"}]`)
	}))
	defer board.Close()
	s.LeverBaseURL = board.URL
	job, _, err := jobs.Upsert(ctx, db, user, jobs.Posting{Source: "url", URL: link, Title: "(fetching…)"})
	if err != nil {
		t.Fatal(err)
	}
	app, err := jobs.OpenApplication(ctx, db, user, job)
	if err != nil {
		t.Fatal(err)
	}
	task := work.Task{UserID: user, Kind: "fetch_job:" + job}
	task.ID, err = queue.Enqueue(ctx, db, user, task.Kind, map[string]string{"job": job})
	if err != nil {
		t.Fatal(err)
	}
	if err := s.FetchJob(ctx, &task); err != nil {
		t.Fatal(err)
	}
	// A crash after the fetch committed but before the queue acknowledged it must not
	// re-enqueue even when evaluation has already run to completion.
	if _, err := db.Exec(ctx, `UPDATE task_queue SET status='done' WHERE kind=$1 AND user_id=$2`, "evaluate:"+app, user); err != nil {
		t.Fatal(err)
	}
	if err := s.FetchJob(ctx, &task); err != nil {
		t.Fatal(err)
	}
	var source, title, description string
	var evaluations, fetched int
	err = db.QueryRow(ctx, `SELECT source,title,description,(SELECT count(*) FROM task_queue WHERE user_id=$2 AND kind=$3),(SELECT count(*) FROM events WHERE user_id=$2 AND kind='job.fetched' AND entity_id=$1::uuid::text) FROM jobs WHERE id=$1`, job, user, "evaluate:"+app).Scan(&source, &title, &description, &evaluations, &fetched)
	if err != nil || source != "lever" || title != "Engineer" || description != "Real description\n" || evaluations != 1 || fetched != 1 {
		t.Fatalf("fetched %q, %q, %q; %d evaluations, %d events, error %v", source, title, description, evaluations, fetched, err)
	}
}
