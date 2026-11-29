package profile

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/jackc/pgx/v5"
	"maps"
	"net/http"
	"slices"
	"strings"
)

// tombstoned holds when fact f (a deleted fact) forbids candidate c: the same fact, or a role
// the user deleted by organisation, title and dates.
const tombstoned = `(f.tombstone_key=c.match_key OR f.tombstone_key LIKE c.match_key || '|%' OR c.match_key LIKE f.tombstone_key || '|%')`

func (s *service) startImport(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body apigen.StartImportRequest
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if body.DocumentIds == nil {
		return apperr.Invalid("document_ids required")
	}
	ctx := r.Context()
	var out apigen.StartedImport
	// Only the caller's own documents can join a batch; anything else names nothing.
	wanted := make(map[string]bool, len(body.DocumentIds))
	for _, id := range body.DocumentIds {
		wanted[strings.ToLower(strings.TrimSpace(id))] = true
	}
	err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		if err := tx.QueryRow(ctx, `INSERT INTO import_batches(user_id,status) VALUES ($1,'pending') RETURNING id::text`, u.ID).Scan(&out.Import.ID); err != nil {
			return err
		}
		attached, err := tx.Exec(ctx, `INSERT INTO import_batch_documents(batch_id,document_id) SELECT $1,d.id FROM source_documents d WHERE d.user_id=$3 AND d.id::text=ANY($2::text[])`, out.Import.ID, slices.Collect(maps.Keys(wanted)), u.ID)
		if err != nil {
			return err
		}
		if int(attached.RowsAffected()) != len(wanted) {
			return apperr.Invalid("document_ids must name your own documents")
		}
		_, err = s.queue.Enqueue(ctx, tx, u.ID, "extract:"+out.Import.ID, nil)
		return err
	})
	if err != nil {
		return err
	}
	s.queue.Wake()
	out.Import.Status = "extracting"
	out.Import.Candidates = []apigen.CandidateDto{}
	httpx.WriteJSON(w, 202, out)
	return nil
}

func (s *service) getImport(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	var batch apigen.ImportBatchDto
	err := s.db.QueryRow(ctx, `SELECT id::text,status,error FROM import_batches WHERE id=$1 AND user_id=$2`, r.PathValue("id"), u.ID).Scan(&batch.ID, &batch.Status, &batch.Error)
	if err != nil {
		return err
	}
	// While the batch awaits review, say which candidates apply would skip, so the client
	// can show them as such instead of offering a choice the server will not honour.
	rows, err := s.db.Query(ctx, `SELECT c.id::text,c.section,c.kind,c.text,c.role_meta,c.match_key,c.decision,
  CASE WHEN $3 IN ('applied','failed') THEN NULL
    WHEN EXISTS (SELECT 1 FROM career_facts f WHERE f.user_id=$2 AND f.deleted_at IS NOT NULL AND `+tombstoned+`) THEN 'removed'
    WHEN EXISTS (SELECT 1 FROM career_facts f WHERE f.user_id=$2 AND f.deleted_at IS NULL AND f.match_key=c.match_key) THEN 'duplicate'
  END
  FROM import_candidates c WHERE c.batch_id=$1 AND c.user_id=$2 ORDER BY c.position`, batch.ID, u.ID, batch.Status)
	if err != nil {
		return err
	}
	batch.Candidates, err = pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.CandidateDto, error) {
		var c apigen.CandidateDto
		err := row.Scan(&c.ID, &c.Section, &c.Kind, &c.Text, &c.RoleMeta, &c.MatchKey, &c.Decision, &c.SkipReason)
		if !c.Kind.Valid() {
			c.Kind = "told"
		}
		if !c.Section.Valid() {
			c.Section = "extras"
		}
		return c, err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.ImportBatch{Import: batch})
	return nil
}

func (s *service) decideCandidate(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body apigen.DecideCandidateRequest
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if !body.Decision.Valid() {
		return apperr.Invalid("decision must be accept|reject")
	}
	ctx := r.Context()
	batch := r.PathValue("id")
	err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		// Serialize decisions against each other and against apply.
		var status string
		if err := tx.QueryRow(ctx, `SELECT status FROM import_batches WHERE id=$1 AND user_id=$2 FOR UPDATE`, batch, u.ID).Scan(&status); err != nil {
			return err
		}
		if status != "extracted" && status != "reviewed" {
			return apperr.Conflictf("batch is %s", status)
		}
		changed, err := tx.Exec(ctx, `UPDATE import_candidates SET decision=$4 WHERE batch_id=$1 AND user_id=$2 AND id=$3`, batch, u.ID, r.PathValue("cid"), body.Decision)
		if err != nil {
			return err
		}
		if changed.RowsAffected() == 0 {
			return pgx.ErrNoRows
		}
		_, err = tx.Exec(ctx, `UPDATE import_batches SET status='reviewed', error=NULL, updated_at=now() WHERE id=$1 AND user_id=$2
  AND NOT EXISTS(SELECT 1 FROM import_candidates WHERE batch_id=$1 AND decision='pending')`, batch, u.ID)
		return err
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func (s *service) applyImport(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	batch := r.PathValue("id")
	var out apigen.AppliedImport
	err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		var status string
		if err := tx.QueryRow(ctx, `SELECT status FROM import_batches WHERE id=$1 AND user_id=$2 FOR UPDATE`, batch, u.ID).Scan(&status); err != nil {
			return err
		}
		if status != "reviewed" && status != "extracted" {
			return apperr.Conflictf("batch is %s", status)
		}
		if _, err := tx.Exec(ctx, `UPDATE import_candidates SET decision='accept' WHERE batch_id=$1 AND user_id=$2 AND decision='pending'`, batch, u.ID); err != nil {
			return err
		}
		rows, err := tx.Exec(ctx, `INSERT INTO career_facts(user_id,section,kind,text,role_meta,source,user_owned,answers,match_key)
  SELECT c.user_id,c.section,c.kind,c.text,c.role_meta,'import',false,c.answers,c.match_key FROM import_candidates c
  WHERE c.batch_id=$1 AND c.user_id=$2 AND c.decision='accept' AND NOT EXISTS (
    SELECT 1 FROM career_facts f WHERE f.user_id=$2 AND f.deleted_at IS NOT NULL AND `+tombstoned+`)
  ORDER BY c.position
  ON CONFLICT (user_id,match_key) DO NOTHING`, batch, u.ID)
		if err != nil {
			return err
		}
		out.Applied = rows.RowsAffected()
		_, err = tx.Exec(ctx, `UPDATE import_batches SET status='applied',updated_at=now() WHERE id=$1 AND user_id=$2`, batch, u.ID)
		return err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, out)
	return nil
}
