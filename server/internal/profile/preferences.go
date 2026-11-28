package profile

import (
	"encoding/json"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"net/http"
)

func (s *service) getPreferences(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var prefs json.RawMessage
	err := s.db.QueryRow(r.Context(), `SELECT COALESCE((SELECT jsonb_build_object('roles',roles,'seniority',seniority,'locations',locations,
 'remote',remote,'salary_min',salary_min,'salary_currency',salary_currency,'visa_needed',visa_needed,'exclusions',exclusions,'policy',policy)
 FROM preferences WHERE user_id=$1),'{}')`, u.ID).Scan(&prefs)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, prefs)
	return nil
}

// Missing lists and policy use defaults; explicit JSON null and opaque policy fields survive a round trip.
func (s *service) putPreferences(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var fields map[string]json.RawMessage
	if err := httpx.DecodeJSON(r, &fields); err != nil {
		return err
	}
	remote := "any"
	if mode := fieldAs[string](fields["remote"]); mode != nil {
		remote = *mode
	}
	switch remote {
	case "any", "onsite", "remote", "hybrid":
	default:
		return apperr.Invalid("remote must be any|remote|hybrid|onsite")
	}
	raw := func(key, def string) json.RawMessage {
		if v, ok := fields[key]; ok {
			return v
		}
		return json.RawMessage(def)
	}
	_, err := s.db.Exec(r.Context(), `INSERT INTO preferences(user_id,roles,seniority,locations,remote,salary_min,salary_currency,visa_needed,exclusions,policy)
 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT (user_id) DO UPDATE SET roles=$2,seniority=$3,locations=$4,remote=$5,salary_min=$6,
 salary_currency=$7,visa_needed=$8,exclusions=$9,policy=$10,updated_at=now()`, u.ID, raw("roles", "[]"), fieldAs[string](fields["seniority"]), raw("locations", "[]"), remote,
		fieldAs[int64](fields["salary_min"]), fieldAs[string](fields["salary_currency"]), fieldAs[bool](fields["visa_needed"]), raw("exclusions", "[]"), raw("policy", "{}"))
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func fieldAs[T any](raw json.RawMessage) *T {
	var v *T
	if len(raw) == 0 || json.Unmarshal(raw, &v) != nil {
		return nil
	}
	return v
}
