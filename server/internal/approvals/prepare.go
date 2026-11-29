package approvals

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

// A task ID is also its package's primary key. The publication transaction inserts
// that key together with all asks and the final status, so a retry after commit
// leaves even partially resolved approvals untouched. No lock spans a model call.
func (s *service) prepare(ctx context.Context, task *work.Task) error {
	app := strings.TrimPrefix(task.Kind, "prepare:")
	var done bool
	var title, company, url, description string
	var questions json.RawMessage
	err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		var err error
		done, err = preparedGeneration(ctx, tx, task, app)
		if done || err != nil {
			return err
		}
		if _, err := jobs.SetStatus(ctx, tx, task.UserID, app, jobs.Preparing); err != nil {
			return err
		}
		return tx.QueryRow(ctx, `SELECT j.title,j.company,j.url,j.description,j.requirements->'questions'
			FROM jobs j JOIN applications a ON a.job_id=j.id WHERE a.id=$1`, app).Scan(&title, &company, &url, &description, &questions)
	})
	if done || err != nil {
		return err
	}
	fields := formFields(questions)
	answers, err := s.draftAnswers(ctx, task.UserID, fields)
	if err != nil {
		return err
	}
	cv, cvErr, err := s.tailorCV(ctx, task.UserID, title, company, description)
	if err != nil {
		return err
	}
	return s.change(ctx, task.UserID, func(tx pgx.Tx) error {
		done, err := preparedGeneration(ctx, tx, task, app)
		if done || err != nil {
			return err
		}
		if _, err := tx.Exec(ctx, `UPDATE approvals SET state='superseded' WHERE application_id=$1 AND state='pending'`, app); err != nil {
			return err
		}
		pending := 0
		for i, a := range answers {
			if !fields[i].required || a.Source == apigen.AnswerSourceVerifiedFact || a.Source == apigen.AnswerSourceSavedAnswer {
				continue
			}
			if a.Value == nil {
				pending++
			}
			_, err := tx.Exec(ctx, `INSERT INTO approvals(user_id,application_id,kind,field,question,category,risk,proposed,answer_source,expires_at,created_at)
				VALUES ($1,$2,'screening_answer',$3,$4,$5,$6,$7,$8,now()+interval '7 days',clock_timestamp())`,
				task.UserID, app, a.Field, a.Label, a.Category, a.Risk, a.Value, a.Source)
			if err != nil {
				return err
			}
		}
		adapter := "manual"
		if strings.Contains(url, "greenhouse") {
			adapter = "assisted_greenhouse"
		}
		body, err := json.Marshal(answers)
		if err != nil {
			return err
		}
		_, err = tx.Exec(ctx, `INSERT INTO packages(id,application_id,version,answers,adapter,cv,cv_error)
			SELECT $1,$2,COALESCE(MAX(version),0)+1,$3,$4,$5,$6 FROM packages WHERE application_id=$2`, task.ID, app, body, adapter, cv, cvErr)
		if err != nil {
			return err
		}
		status := jobs.Prepared
		if pending > 0 {
			status = jobs.AwaitingApproval
		}
		if _, err := tx.Exec(ctx, `UPDATE applications SET status=$2,package=$3,updated_at=now() WHERE id=$1`, app, status, body); err != nil {
			return err
		}
		_, err = tx.Exec(ctx, `INSERT INTO approvals(user_id,application_id,kind,question,category,risk,proposed,answer_source,explanation,expires_at,created_at)
			VALUES ($1,$2,'submit_application',$3,'submit','low','submit','verified_fact',
			'Review the package, then approve to open the form.',now()+interval '7 days',clock_timestamp())`,
			task.UserID, app, fmt.Sprintf("Submit %s at %s?", title, company))
		if err != nil {
			return err
		}
		return applicationUpdated(ctx, tx, task.UserID, app, map[string]any{"status": status, "title": title, "company": company, "pending": pending})
	})
}

// Read the generation receipt after obtaining the application lock, so the lookup
// sees anything committed by a concurrent publisher while we waited for it.
func preparedGeneration(ctx context.Context, tx pgx.Tx, task *work.Task, app string) (bool, error) {
	var exists bool
	if err := tx.QueryRow(ctx, `SELECT true FROM applications WHERE id=$1 AND user_id=$2 FOR UPDATE`, app, task.UserID).Scan(&exists); err != nil {
		return false, err
	}
	err := tx.QueryRow(ctx, `SELECT EXISTS(SELECT FROM packages WHERE id=$1 AND application_id=$2)`, task.ID, app).Scan(&exists)
	return exists, err
}
