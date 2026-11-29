package jobs

import (
	"net/http"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

type board struct {
	db    *pgxpool.Pool
	log   *events.Log
	queue *work.Queue
}

// Register mounts the application board, Quick Log and URL ingestion endpoints.
func Register(rt *httpx.Router, db *pgxpool.Pool, log *events.Log, queue *work.Queue) {
	b := board{db, log, queue}
	rt.Authed("GET /v1/applications", b.list)
	rt.Authed("POST /v1/applications", b.quickLog)
	rt.Authed("POST /v1/jobs", b.addURL)
}

func (b board) list(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	apps, err := ListApplications(r.Context(), b.db, u.ID, 50)
	if err == nil {
		httpx.WriteJSON(w, 200, apigen.Applications{Applications: apps})
	}
	return err
}

func optionalText(s *string) string {
	if s == nil {
		return ""
	}
	return strings.TrimSpace(*s)
}

// Pointers distinguish a missing mandatory field from a legitimate zero or empty currency.
type compensationFields struct {
	Annual   *uint32 `json:"annual"`
	Currency *string `json:"currency"`
	Detail   *string `json:"detail"`
}

func (c *compensationFields) complete() bool {
	return c != nil && c.Annual != nil && c.Currency != nil
}

func (b board) quickLog(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req struct {
		apigen.LogApplicationRequest
		Compensation *compensationFields `json:"compensation"`
	}
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	if req.Compensation != nil && !req.Compensation.complete() {
		return apperr.Invalid("compensation requires annual and currency")
	}
	company, role := strings.TrimSpace(req.Company), strings.TrimSpace(req.Role)
	location, url, note := optionalText(req.Location), optionalText(req.URL), optionalText(req.Note)
	if company == "" || role == "" {
		return apperr.Invalid("company and role are required")
	}
	if utf8.RuneCountInString(company) > 200 || utf8.RuneCountInString(role) > 200 || utf8.RuneCountInString(location) > 200 || utf8.RuneCountInString(url) > 2000 || utf8.RuneCountInString(note) > 2000 {
		return apperr.Invalid("a field is too long")
	}
	switch Status(req.Status) {
	case Submitted, Assessment, Interview, Offer:
	default:
		return apperr.Invalid("status must be one of submitted, assessment, interview, offer")
	}
	day, err := time.Parse(time.DateOnly, req.AppliedOn)
	if err != nil {
		return apperr.Invalid("applied_on must be a date")
	}
	ctx := r.Context()
	var app string
	err = store.InTx(ctx, b.db, func(tx pgx.Tx) error {
		job, _, err := Upsert(ctx, tx, u.ID, Posting{Source: "manual", Company: company, Title: role, Location: location, URL: url})
		if err != nil {
			return err
		}
		if location != "" {
			if _, err := tx.Exec(ctx, `UPDATE jobs SET location=$3 WHERE id=$1 AND user_id=$2`, job, u.ID, location); err != nil {
				return err
			}
		}
		app, err = OpenApplication(ctx, tx, u.ID, job)
		if err != nil {
			return err
		}
		_, err = tx.Exec(ctx, `UPDATE applications a SET status=$3, submitted_at=CASE WHEN $4::date >= (now() AT TIME ZONE u.tz)::date THEN now() ELSE ($4::date + time '12:00') AT TIME ZONE u.tz END,
		compensation=COALESCE($5,compensation),notes=CASE WHEN $6='' THEN notes WHEN notes='' THEN $6 ELSE notes||E'\n'||$6 END,updated_at=now()
		FROM users u WHERE a.id=$1 AND a.user_id=$2 AND u.id=a.user_id`, app, u.ID, req.Status, day, req.Compensation, note)
		if err != nil {
			return err
		}
		_, err = events.Append(ctx, tx, u.ID, "application.updated", "application", app, map[string]string{"status": string(req.Status), "message": "Logged " + company + " · " + role})
		return err
	})
	if err != nil {
		return err
	}
	b.log.Bus().Notify(u.ID)
	httpx.WriteJSON(w, 201, apigen.LoggedApplication{ID: app})
	return nil
}

func (b board) addURL(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.AddJobRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	url, note := strings.TrimSpace(req.URL), optionalText(req.Note)
	if !strings.HasPrefix(url, "https://") && !strings.HasPrefix(url, "http://") {
		return apperr.Invalid("an http(s) job url is required")
	}
	if utf8.RuneCountInString(url) > 2000 {
		return apperr.Invalid("url is limited to 2000 characters")
	}
	if utf8.RuneCountInString(note) > 1000 {
		return apperr.Invalid("note is limited to 1000 characters")
	}
	ctx := r.Context()
	var added apigen.AddedJob
	err := store.InTx(ctx, b.db, func(tx pgx.Tx) error {
		job, _, err := Upsert(ctx, tx, u.ID, Posting{Source: "url", Title: "(fetching…)", URL: url})
		if err != nil {
			return err
		}
		app, err := OpenApplication(ctx, tx, u.ID, job)
		if err != nil {
			return err
		}
		if note != "" {
			if _, err := tx.Exec(ctx, `UPDATE applications SET notes=$3 WHERE id=$1 AND user_id=$2`, app, u.ID, note); err != nil {
				return err
			}
		}
		added = apigen.AddedJob{Job: job, Application: app}
		_, err = b.queue.Enqueue(ctx, tx, u.ID, "fetch_job:"+job, map[string]string{"job": job})
		return err
	})
	if err != nil {
		return err
	}
	b.queue.Wake()
	httpx.WriteJSON(w, 201, added)
	return nil
}
