package profile

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/jackc/pgx/v5"
	"net/http"
	"strconv"
)

// maxFactKey keeps a fact's match key within what the unique (user_id, match_key) index can hold.
const maxFactKey = 2000

const factColumns = `id, section, kind, text, role_meta, source, user_owned, differs, answers`

func scanFact(row pgx.Row) (apigen.FactDto, error) {
	var f apigen.FactDto
	var m apigen.RoleMeta
	err := row.Scan(&f.ID, &f.Section, &f.Kind, &f.Text, &m, &f.Source, &f.UserOwned, &f.Differs, &f.Answers)
	if m != (apigen.RoleMeta{}) {
		f.RoleMeta = &m
	}
	if !f.Kind.Valid() {
		f.Kind = "told"
	}
	if !f.Section.Valid() {
		f.Section = apigen.ProfileSection(factkey.Section(string(f.Kind)))
	}
	return f, err
}

func (s *service) listFacts(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	rows, err := s.db.Query(r.Context(), `SELECT `+factColumns+` FROM career_facts WHERE user_id=$1 AND deleted_at IS NULL ORDER BY section,id`, u.ID)
	if err != nil {
		return err
	}
	facts, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.FactDto, error) { return scanFact(row) })
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Facts{Facts: facts})
	return nil
}

func (s *service) createFact(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	// A pointer distinguishes a missing required text field from an explicitly empty fact.
	var body struct {
		apigen.NewFactDto
		Text *string `json:"text"`
	}
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if body.Text == nil {
		return apperr.Invalid("text required")
	}
	if !body.Kind.Valid() {
		return apperr.Invalid("unknown fact kind")
	}
	var meta apigen.RoleMeta
	if body.RoleMeta != nil {
		meta = apigen.RoleMeta(*body.RoleMeta)
	}
	key := factkey.MatchKey(string(body.Kind), *body.Text, meta.Org)
	if len(key) > maxFactKey {
		return apperr.Invalid("text is too long")
	}
	f, err := scanFact(s.db.QueryRow(r.Context(), `INSERT INTO career_facts
 (user_id,section,kind,text,role_meta,source,user_owned,differs,answers,match_key)
 VALUES ($1,$2,$3,$4,$5,COALESCE($6,'user'),true,false,$7,$8)
ON CONFLICT (user_id,match_key) DO UPDATE SET text=EXCLUDED.text,role_meta=EXCLUDED.role_meta,deleted_at=NULL,tombstone_key=NULL,
 differs=career_facts.user_owned AND career_facts.text<>EXCLUDED.text RETURNING `+factColumns,
		u.ID, factkey.Section(string(body.Kind)), body.Kind, *body.Text, meta, body.Source, body.Answers, key))
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 201, apigen.SingleFact{Fact: f})
	return nil
}

func (s *service) updateFact(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		return apperr.Invalid("invalid fact id")
	}
	var body apigen.UpdateFactRequest
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	var meta *apigen.RoleMeta
	if body.RoleMeta != nil {
		m := apigen.RoleMeta(*body.RoleMeta)
		meta = &m
	}
	f, err := scanFact(s.db.QueryRow(r.Context(), `UPDATE career_facts SET text=COALESCE($3,text), role_meta=COALESCE($4,role_meta),
 user_owned=true,differs=true,updated_at=now() WHERE user_id=$1 AND id=$2 AND deleted_at IS NULL RETURNING `+factColumns, u.ID, id, body.Text, meta))
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.SingleFact{Fact: f})
	return nil
}

func (s *service) deleteFact(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		return apperr.Invalid("invalid fact id")
	}
	ctx := r.Context()
	err = store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		var kind, text string
		var meta apigen.RoleMeta
		err := tx.QueryRow(ctx, `SELECT kind,text,role_meta FROM career_facts WHERE user_id=$1 AND id=$2 AND deleted_at IS NULL FOR UPDATE`, u.ID, id).Scan(&kind, &text, &meta)
		if err != nil {
			return err
		}
		if factkey.Section(kind) == "" {
			kind = "told"
		}
		key := factkey.TombstoneKey(kind, text, meta.Org, value(meta.Title), value(meta.Dates))
		_, err = tx.Exec(ctx, `UPDATE career_facts SET deleted_at=now(),tombstone_key=$3 WHERE user_id=$1 AND id=$2`, u.ID, id, key)
		return err
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func value(s *string) string {
	if s != nil {
		return *s
	}
	return ""
}

func (s *service) createTombstone(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body apigen.TombstoneRequest
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if body.Key == "" {
		return apperr.Invalid("key required")
	}
	_, err := s.db.Exec(r.Context(), `INSERT INTO career_facts (user_id,section,kind,text,role_meta,source,user_owned,match_key,tombstone_key,deleted_at)
 VALUES ($1,'told_user','told','','{}','migration',true,$2,$3,now()) ON CONFLICT (user_id,match_key) DO UPDATE SET deleted_at=now(),tombstone_key=$3`, u.ID, "migration|"+body.Key, body.Key)
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}
