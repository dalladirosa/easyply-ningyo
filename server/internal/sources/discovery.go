package sources

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/notify"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

type boardCounts struct {
	Discovered int `json:"discovered"`
	New        int `json:"new"`
}
type progress struct {
	Boards   map[string]boardCounts `json:"boards"`
	Finished bool                   `json:"finished"`
}

// Discover commits one complete board at a time. Each board's counts are checkpointed
// with its changes, so a reclaimed lease neither duplicates alerts nor loses counts.
func (s *Service) Discover(ctx context.Context, t *work.Task) error {
	var p progress
	if err := json.Unmarshal(t.Payload, &p); err != nil {
		return err
	}
	if p.Finished {
		return nil
	}
	sources, err := readSources(ctx, s.db, t.UserID)
	if err != nil {
		return err
	}
	for _, src := range sources {
		key := src.Ats + "/" + src.Token
		if _, done := p.Boards[key]; done {
			continue
		}
		postings, fetchErr := s.fetch(ctx, src.Ats, src.Token)
		err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
			var done bool
			err := tx.QueryRow(ctx, `SELECT COALESCE(payload->'boards' ? $2,false) FROM task_queue WHERE id=$1 FOR UPDATE`, t.ID, key).Scan(&done)
			if err != nil || done {
				return err
			}
			counts := boardCounts{Discovered: len(postings)}
			matching := 0
			for _, posting := range postings {
				if src.matches(posting.Title) {
					matching++
				}
			}
			if err := recordCheck(ctx, tx, t.UserID, src, fetchErr, len(postings), matching); err != nil {
				return err
			}
			if fetchErr != nil {
				_, err = events.Append(ctx, tx, t.UserID, "source.error", "source", src.Token, map[string]any{"ats": src.Ats, "error": fetchErr.Error(), "status": statusOf(fetchErr)})
			} else {
				counts.New, err = s.reconcile(ctx, tx, t.UserID, src, postings)
			}
			if err != nil {
				return err
			}
			_, err = tx.Exec(ctx, `UPDATE task_queue SET payload=jsonb_set(payload,'{boards}',COALESCE(payload->'boards','{}') || jsonb_build_object($2::text,$3::jsonb)) WHERE id=$1`, t.ID, key, counts)
			return err
		})
		if err != nil {
			return err
		}
		s.log.Bus().Notify(t.UserID)
		s.queue.Wake()
	}
	err = store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		var checkpoint []byte
		err := tx.QueryRow(ctx, `UPDATE task_queue SET payload=payload||'{"finished":true}'::jsonb WHERE id=$1 AND NOT payload ? 'finished' RETURNING payload`, t.ID).Scan(&checkpoint)
		if errors.Is(err, pgx.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		if err := json.Unmarshal(checkpoint, &p); err != nil {
			return err
		}
		var total boardCounts
		for _, c := range p.Boards {
			total.Discovered += c.Discovered
			total.New += c.New
		}
		_, err = events.Append(ctx, tx, t.UserID, "discovery.finished", "agent", "", map[string]int{"discovered": total.Discovered, "new": total.New, "sources": len(sources)})
		return err
	})
	if err == nil {
		s.log.Bus().Notify(t.UserID)
	}
	return err
}

func statusOf(err error) *int {
	var status httpStatusError
	if errors.As(err, &status) {
		return &status.code
	}
	return nil
}
func recordCheck(ctx context.Context, q store.Querier, user string, src source, fetchErr error, open, matching int) error {
	var detail *string
	if fetchErr != nil {
		msg := fetchErr.Error()
		detail = &msg
	}
	_, err := q.Exec(ctx, `INSERT INTO source_checks(user_id,ats,token,checked_at,ok,status_code,error,failing_since,open_count,matching_count) VALUES($1,$2,$3,now(),$4,$5,$6,CASE WHEN $4 THEN NULL ELSE now() END,$7,$8)
	ON CONFLICT (user_id,ats,token) DO UPDATE SET checked_at=now(),ok=$4,status_code=$5,error=$6,failing_since=CASE WHEN $4 THEN NULL ELSE COALESCE(source_checks.failing_since,now()) END,
	open_count=CASE WHEN $4 THEN $7 ELSE source_checks.open_count END,matching_count=CASE WHEN $4 THEN $8 ELSE source_checks.matching_count END`, user, src.Ats, src.Token, fetchErr == nil, statusOf(fetchErr), detail, open, matching)
	return err
}
func (s *Service) reconcile(ctx context.Context, q store.Querier, user string, src source, posts []jobs.Posting) (int, error) {
	listed := make([]string, 0, len(posts))
	added := 0
	for _, p := range posts {
		if p.ExternalID != "" {
			listed = append(listed, p.ExternalID)
		}
		id, inserted, err := jobs.Upsert(ctx, q, user, p)
		if err != nil {
			return 0, err
		}
		if _, err := q.Exec(ctx, `UPDATE jobs SET board=$2,closed_at=NULL WHERE id=$1`, id, src.Token); err != nil {
			return 0, err
		}
		if !inserted {
			continue
		}
		app, err := jobs.OpenApplication(ctx, q, user, id)
		if err != nil {
			return 0, err
		}
		predraft := src.Alert && src.matches(p.Title)
		if _, err := s.queue.Enqueue(ctx, q, user, "evaluate:"+app, map[string]bool{"predraft": predraft}); err != nil {
			return 0, err
		}
		if predraft {
			company := p.Company
			if src.Company != nil {
				company = *src.Company
			}
			if _, err := notify.Append(ctx, q, user, notify.Notification{Kind: "watch.match", Title: company + " opened a role you watch", Body: p.Title, Priority: 1, EntityKind: "application", EntityID: app}); err != nil {
				return 0, err
			}
		}
		added++
	}
	// An adapter may have URLs but no stable IDs. Ingest those postings, but
	// don't infer that a previously identified role disappeared.
	if len(listed) != len(posts) {
		return added, nil
	}
	return added, closeMissing(ctx, q, user, src, listed)
}
func closeMissing(ctx context.Context, q store.Querier, user string, src source, listed []string) error {
	rows, err := q.Query(ctx, `UPDATE jobs SET closed_at=now() WHERE user_id=$1 AND source=$2 AND board=$3 AND closed_at IS NULL AND external_id IS NOT NULL AND NOT(external_id=ANY($4)) RETURNING id::text,title,company`, user, src.Ats, src.Token, listed)
	if err != nil {
		return err
	}
	type closedJob struct{ ID, Title, Company string }
	closed, err := pgx.CollectRows(rows, pgx.RowToStructByPos[closedJob])
	if err != nil {
		return err
	}
	for _, j := range closed {
		var n int
		var draft bool
		err = q.QueryRow(ctx, `WITH archived AS (UPDATE applications SET status='closed',updated_at=now() WHERE job_id=$1 AND user_id=$2 AND status IN ('discovered','evaluated','shortlisted','needs_review','preparing','awaiting_approval','prepared','ready_to_submit','manual_handoff') RETURNING id,package IS NOT NULL AS draft),
	superseded AS (UPDATE approvals SET state='superseded' WHERE user_id=$2 AND state='pending' AND application_id IN (SELECT id FROM archived)) SELECT count(*),COALESCE(bool_or(draft),false) FROM archived`, j.ID, user).Scan(&n, &draft)
		if err != nil {
			return err
		}
		msg := j.Company + " — " + j.Title + " closed"
		if draft {
			msg += "; unsubmitted draft archived"
		}
		if _, err := events.Append(ctx, q, user, "job.closed", "job", j.ID, map[string]any{"title": j.Title, "company": j.Company, "draft": draft, "archived": n, "message": msg}); err != nil {
			return err
		}
	}
	return nil
}

// FetchJob never requests arbitrary pasted URLs. For an unsupported URL or a delisted
// board posting the stub is kept, but its open card is still queued for evaluation.
func (s *Service) FetchJob(ctx context.Context, t *work.Task) error {
	job, ok := strings.CutPrefix(t.Kind, "fetch_job:")
	if !ok || job == "" {
		return fmt.Errorf("bad fetch job kind %q", t.Kind)
	}
	var link, source string
	var finished bool
	err := s.db.QueryRow(ctx, `SELECT j.url,j.source,t.payload ? 'finished' FROM jobs j JOIN task_queue t ON t.id=$3 WHERE j.id=$1 AND j.user_id=$2`, job, t.UserID, t.ID).Scan(&link, &source, &finished)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil
	}
	if err != nil || finished {
		return err
	}
	var match *jobs.Posting
	if ats, token := parseBoard(link); source == "url" && ats != "" {
		posts, err := s.fetch(ctx, ats, token)
		if err != nil {
			return err
		}
		for i := range posts {
			if posts[i].URL == link {
				match = &posts[i]
				break
			}
		}
	}
	err = store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		tag, err := tx.Exec(ctx, `UPDATE task_queue SET payload=payload||'{"finished":true}'::jsonb WHERE id=$1 AND NOT payload ? 'finished'`, t.ID)
		if err != nil || tag.RowsAffected() == 0 {
			return err
		}
		if match != nil {
			_, err := tx.Exec(ctx, `UPDATE jobs SET title=$2,company=$3,location=NULLIF($4,''),description=$5,external_id=COALESCE(NULLIF($6,''),external_id),source=$7 WHERE id=$1 AND user_id=$8`, job, match.Title, match.Company, match.Location, match.Description, match.ExternalID, match.Source, t.UserID)
			if err != nil {
				return err
			}
		}
		rows, err := tx.Query(ctx, `SELECT id::text FROM applications WHERE user_id=$1 AND job_id=$2 AND status IN ('discovered','evaluated')`, t.UserID, job)
		if err != nil {
			return err
		}
		apps, err := pgx.CollectRows(rows, pgx.RowTo[string])
		if err != nil {
			return err
		}
		for _, app := range apps {
			if _, err := s.queue.Enqueue(ctx, tx, t.UserID, "evaluate:"+app, map[string]bool{"predraft": false}); err != nil {
				return err
			}
		}
		_, err = events.Append(ctx, tx, t.UserID, "job.fetched", "job", job, nil)
		return err
	})
	if err == nil {
		s.log.Bus().Notify(t.UserID)
		s.queue.Wake()
	}
	return err
}
