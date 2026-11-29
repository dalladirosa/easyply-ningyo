package profile

import (
	"context"
	"encoding/json"
	"errors"
	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/document"
	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
	"strings"
	"time"
)

const extractPrompt = `Extract career facts. Return ONLY JSON: {"candidates":[{"kind":"role|bullet|skill|education|contact|summary|certification|project|language|link|location|work_authorization|told","text":"...","role":{"org":"","title":"","dates":""}}]}`

// An extracting batch can be resumed after lease expiry. The terminal status and
// its entire candidate set commit together, so a replay never duplicates candidates.
func (s *service) extract(ctx context.Context, t *work.Task) error {
	batch := strings.TrimPrefix(t.Kind, "extract:")
	row, err := s.db.Exec(ctx, `UPDATE import_batches SET status='extracting',error=NULL,updated_at=now() WHERE id=$1 AND user_id=$2 AND status IN ('pending','extracting')`, batch, t.UserID)
	if err != nil || row.RowsAffected() == 0 {
		return err
	}
	cs, err := s.extractCandidates(ctx, t.UserID, batch)
	if err != nil {
		if ctx.Err() != nil {
			return ctx.Err()
		} // shutting down: leave the batch resumable
		message := err.Error()
		if errors.Is(err, pgx.ErrNoRows) {
			message = "not found"
		}
		_, err = s.db.Exec(ctx, `UPDATE import_batches SET status='failed',error=$3,updated_at=now() WHERE id=$1 AND user_id=$2 AND status='extracting'`, batch, t.UserID, message)
		return err
	}
	return store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		changed, err := tx.Exec(ctx, `UPDATE import_batches SET status='extracted',error=NULL,updated_at=now() WHERE id=$1 AND user_id=$2 AND status='extracting'`, batch, t.UserID)
		if err != nil || changed.RowsAffected() == 0 {
			return err
		}
		for _, c := range cs {
			_, err := tx.Exec(ctx, `INSERT INTO import_candidates(batch_id,user_id,section,kind,text,role_meta,match_key) VALUES ($1,$2,$3,$4,$5,$6,$7)`, batch, t.UserID, factkey.Section(c.kind), c.kind, c.text, c.role, factkey.MatchKey(c.kind, c.text, c.role.Org))
			if err != nil {
				return err
			}
		}
		return nil
	})
}

func (s *service) extractCandidates(ctx context.Context, user, batch string) ([]candidate, error) {
	rows, err := s.db.Query(ctx, `SELECT document_id::text FROM import_batch_documents WHERE batch_id=$1`, batch)
	if err != nil {
		return nil, err
	}
	ids, err := pgx.CollectRows(rows, pgx.RowTo[string])
	if err != nil {
		return nil, err
	}
	var input strings.Builder
	input.WriteString("Documents:\n")
	for _, id := range ids {
		name, ct, plain, err := s.plaintext(ctx, user, id)
		if err != nil {
			return nil, err
		}
		text, err := document.Text(ctx, ct, plain)
		if err != nil {
			return nil, err
		}
		input.WriteString("\n===== ")
		input.WriteString(name)
		input.WriteString(" =====\n")
		input.WriteString(text)
	}
	model, err := s.models.ForUser(ctx, user, ai.Primary)
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	completion, err := model.Complete(ctx, extractPrompt, input.String())
	if err != nil {
		return nil, err
	}
	return parseCandidates(completion.Text)
}

type candidate struct {
	kind, text string
	role       apigen.RoleMeta
}

// The provider may wrap the object in a code fence or prose. Unknown kinds,
// missing or blank text and non-object entries are not candidates.
func parseCandidates(reply string) ([]candidate, error) {
	first, last := strings.IndexByte(reply, '{'), strings.LastIndexByte(reply, '}')
	if first < 0 || last < first {
		return nil, apperr.UpstreamErr("no json in response", nil)
	}
	var obj map[string]any
	if err := json.Unmarshal([]byte(reply[first:last+1]), &obj); err != nil {
		return nil, apperr.Invalid("%v", err)
	}
	arr, ok := obj["candidates"].([]any)
	if !ok {
		return nil, apperr.UpstreamErr("response lacks candidates[]", nil)
	}
	out := make([]candidate, 0, len(arr))
	for _, v := range arr {
		c, _ := v.(map[string]any)
		kind, _ := c["kind"].(string)
		text, _ := c["text"].(string)
		text = strings.TrimSpace(text)
		if factkey.Section(kind) == "" || text == "" {
			continue
		}
		role, _ := c["role"].(map[string]any)
		field := func(key string) *string {
			s, ok := role[key].(string)
			if !ok {
				return nil
			}
			return &s
		}
		out = append(out, candidate{kind, text, apigen.RoleMeta{Org: field("org"), Title: field("title"), Dates: field("dates"), RoleRef: field("role_ref")}})
	}
	return out, nil
}
