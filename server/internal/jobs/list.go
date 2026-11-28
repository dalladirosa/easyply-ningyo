package jobs

import (
	"context"
	"encoding/json"
	"strings"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// ListApplications returns the most recently touched cards and their stage histories,
// oldest change first. Closed and skipped cards have no board column.
func ListApplications(ctx context.Context, q store.Querier, user string, limit int) ([]apigen.ApplicationSummary, error) {
	rows, err := q.Query(ctx, `SELECT a.id::text, a.status, a.score, a.notes, a.compensation, a.updated_at,
		j.company, j.title, j.location, NULLIF(j.url, '') FROM applications a JOIN jobs j ON j.id=a.job_id
		WHERE a.user_id=$1 ORDER BY a.updated_at DESC LIMIT $2`, user, limit)
	if err != nil {
		return nil, err
	}
	apps, err := pgx.CollectRows(rows, func(r pgx.CollectableRow) (apigen.ApplicationSummary, error) {
		var a apigen.ApplicationSummary
		var status, notes string
		var compensation []byte
		err := r.Scan(&a.ID, &status, &a.Score, &notes, &compensation, &a.UpdatedAt, &a.Company, &a.Role, &a.Location, &a.URL)
		stage := ParseStatus(status)
		a.Status = apigen.ApplicationStatus(stage)
		a.Column = boardColumn(stage)
		a.Timeline = []apigen.StageEvent{}
		if a.Score != nil && (*a.Score < 0 || *a.Score > 255) {
			a.Score = nil
		}
		if notes = strings.TrimSpace(notes); notes != "" {
			a.Notes = &notes
		}
		if len(compensation) > 0 {
			var c compensationFields
			if json.Unmarshal(compensation, &c) == nil && c.complete() {
				a.Compensation = &apigen.Compensation{Annual: *c.Annual, Currency: *c.Currency, Detail: c.Detail}
			}
		}
		return a, err
	})
	if err != nil || len(apps) == 0 {
		return apps, err
	}
	ids := make([]string, len(apps))
	index := make(map[string]int, len(apps))
	for i := range apps {
		ids[i] = apps[i].ID
		index[ids[i]] = i
	}
	history, err := q.Query(ctx, `SELECT entity_id,payload->>'status',created_at FROM events WHERE user_id=$1
		AND kind='application.updated' AND entity_id=ANY($2) AND payload ? 'status' ORDER BY seq`, user, ids)
	if err != nil {
		return nil, err
	}
	defer history.Close()
	for history.Next() {
		var id, status string
		var stage apigen.StageEvent
		if err := history.Scan(&id, &status, &stage.At); err != nil {
			return nil, err
		}
		stage.Status = apigen.ApplicationStatus(ParseStatus(status))
		i := index[id]
		apps[i].Timeline = append(apps[i].Timeline, stage)
	}
	return apps, history.Err()
}

func boardColumn(status Status) *apigen.BoardColumn {
	column := apigen.BoardColumn(status)
	switch status {
	case Discovered, Evaluated:
		column = apigen.BoardColumnDiscovered
	case Preparing, Prepared:
		column = apigen.BoardColumnPreparing
	case AwaitingApproval, ReadyToSubmit, Submitting, ManualHandoff:
		column = apigen.BoardColumnAwaitingApproval
	case Failed, NeedsReview:
		column = apigen.BoardColumnAttention
	case Submitted, Unconfirmed:
		column = apigen.BoardColumnApplied
	case Skipped, Closed:
		return nil
	}
	return &column
}
