package sources

import (
	"context"
	"errors"
	"net/http"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

type source struct {
	Ats     string   `json:"ats"`
	Token   string   `json:"token"`
	Company *string  `json:"company"`
	Roles   []string `json:"roles"`
	Alert   bool     `json:"alert"`
}

func (s source) matches(title string) bool {
	title = strings.ToLower(title)
	return len(s.Roles) == 0 || slices.ContainsFunc(s.Roles, func(role string) bool { return strings.Contains(title, strings.ToLower(role)) })
}

// sourcesCTE normalizes the free-form policy just as the board editor does. Entries
// without a board key and non-string keywords in an otherwise valid entry are ignored.
const sourcesCTE = `WITH sources AS (SELECT v->>'ats' AS ats,v->>'token' AS token,CASE WHEN jsonb_typeof(v->'company')='string' THEN v->>'company' END AS company,
	ARRAY(SELECT kw#>>'{}' FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v->'roles')='array' THEN v->'roles' ELSE '[]' END) kw WHERE jsonb_typeof(kw)='string') AS roles,
	COALESCE(v->'alert'='true'::jsonb,false) AS alert,ord FROM preferences CROSS JOIN LATERAL jsonb_array_elements(CASE WHEN jsonb_typeof(policy->'sources')='array' THEN policy->'sources' ELSE '[]' END) WITH ORDINALITY AS entries(v,ord)
	WHERE user_id=$1 AND jsonb_typeof(v->'ats')='string' AND v->>'ats'<>'' AND jsonb_typeof(v->'token')='string' AND v->>'token'<>'') `

func readSources(ctx context.Context, q store.Querier, user string) ([]source, error) {
	rows, err := q.Query(ctx, sourcesCTE+`SELECT ats,token,company,roles,alert FROM sources ORDER BY ord`, user)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, pgx.RowToStructByPos[source])
}

// Mount registers watchlist reads, edits, and link resolution.
func (s *Service) Mount(rt *httpx.Router) {
	rt.Authed("GET /v1/sources", s.list)
	rt.Authed("POST /v1/sources", s.add)
	rt.Authed("PATCH /v1/sources", s.update)
	rt.Authed("POST /v1/sources/resolve", s.resolve)
}
func (s *Service) list(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	rows, err := s.db.Query(r.Context(), sourcesCTE+`SELECT s.ats,s.token,s.company,s.roles,s.alert,to_jsonb(c)-'user_id'-'ats'-'token',
	COALESCE((SELECT jsonb_agg(to_jsonb(h) ORDER BY h.closed_at DESC) FROM (SELECT j.title,j.closed_at,EXISTS (SELECT 1 FROM applications a WHERE a.job_id=j.id AND a.status='closed' AND a.package IS NOT NULL) AS draft FROM jobs j WHERE j.user_id=$1 AND j.source=s.ats AND j.board=s.token AND j.closed_at>now()-interval '7 days' ORDER BY j.closed_at DESC LIMIT 3) h),'[]')
	FROM sources s LEFT JOIN source_checks c ON c.user_id=$1 AND c.ats=s.ats AND c.token=s.token ORDER BY s.ord`, u.ID)
	if err != nil {
		return err
	}
	boards, err := pgx.CollectRows(rows, func(r pgx.CollectableRow) (apigen.WatchedSource, error) {
		var b apigen.WatchedSource
		err := r.Scan(&b.Ats, &b.Token, &b.Company, &b.Roles, &b.Alert, &b.Check, &b.Closed)
		return b, err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Watchlist{Sources: boards})
	return nil
}
func boardHint() error {
	return apperr.Invalid("paste a Greenhouse, Lever or Ashby link (board or job)")
}
func cleanRoles(roles *[]string) ([]string, error) {
	var cleaned = []string{}
	if roles != nil {
		for _, r := range *roles {
			r = strings.TrimSpace(r)
			if r != "" {
				cleaned = append(cleaned, r)
				if len(cleaned) > 10 || utf8.RuneCountInString(r) > 60 {
					return nil, apperr.Invalid("watch at most 10 roles of 60 characters")
				}
			}
		}
	}
	return cleaned, nil
}

func (s *Service) resolve(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.ResolveSourceRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	link := strings.TrimSpace(req.URL)
	ats, token := parseBoard(link)
	if ats == "" {
		return boardHint()
	}
	ctx := r.Context()
	posts, err := s.fetch(ctx, ats, token)
	if err != nil {
		return err
	}
	v := apigen.ResolvedSource{Ats: apigen.BoardPlatform(ats), Token: token, Company: token, Roles: []string{}, OpenCount: int32(len(posts)), Listing: "board"}
	if len(posts) > 0 {
		v.Company = posts[0].Company
	}
	_, rest, _ := strings.Cut(link, "/"+token)
	jobLink := len(strings.Trim(rest, "/")) > 1
	if jobLink {
		v.Listing = "closed"
	}
	for i := range posts {
		p := &posts[i]
		if strings.TrimRight(link, "/") == strings.TrimRight(p.URL, "/") || p.ExternalID != "" && strings.Contains(link, p.ExternalID) {
			v.Title = &p.Title
			if jobLink {
				v.Listing = "open"
			}
			break
		}
	}
	if v.Title == nil {
		err := s.db.QueryRow(ctx, `SELECT title FROM jobs WHERE user_id=$1 AND url=$2 LIMIT 1`, u.ID, link).Scan(&v.Title)
		if err != nil && !errors.Is(err, pgx.ErrNoRows) {
			return err
		}
	}
	if v.Title != nil {
		v.Roles = append(v.Roles, *v.Title)
	}
	var preferred []string
	err = s.db.QueryRow(ctx, `SELECT ARRAY(SELECT kw#>>'{}' FROM jsonb_array_elements(CASE WHEN jsonb_typeof(roles)='array' THEN roles ELSE '[]' END) kw WHERE jsonb_typeof(kw)='string') FROM preferences WHERE user_id=$1`, u.ID).Scan(&preferred)
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return err
	}
	for _, kw := range preferred {
		if !slices.ContainsFunc(v.Roles, func(role string) bool { return strings.EqualFold(role, kw) }) {
			v.Roles = append(v.Roles, kw)
			if len(v.Roles) == 5 {
				break
			}
		}
	}
	probe := source{Roles: v.Roles}
	for _, post := range posts {
		if probe.matches(post.Title) {
			v.MatchingCount++
		}
	}
	httpx.WriteJSON(w, 200, v)
	return nil
}

// editSources serializes read-modify-write operations on one user's policy without
// holding a database connection during the board reachability probe.
func (s *Service) editSources(ctx context.Context, user string, edit func(pgx.Tx, []source) ([]source, error)) error {
	return store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		_, err := tx.Exec(ctx, `INSERT INTO preferences(user_id) VALUES($1) ON CONFLICT(user_id) DO NOTHING`, user)
		if err != nil {
			return err
		}
		if _, err := tx.Exec(ctx, `SELECT 1 FROM preferences WHERE user_id=$1 FOR UPDATE`, user); err != nil {
			return err
		}
		boards, err := readSources(ctx, tx, user)
		if err != nil {
			return err
		}
		boards, err = edit(tx, boards)
		if err != nil {
			return err
		}
		_, err = tx.Exec(ctx, `UPDATE preferences SET policy=jsonb_set(COALESCE(policy,'{}'),'{sources}',$2),updated_at=now() WHERE user_id=$1`, user, boards)
		return err
	})
}
func (s *Service) add(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.AddSourceRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	ats, token := parseBoard(strings.TrimSpace(req.URL))
	if ats == "" {
		return boardHint()
	}
	roles, err := cleanRoles(req.Roles)
	if err != nil {
		return err
	}
	ctx := r.Context()
	posts, err := s.fetch(ctx, ats, token)
	if err != nil {
		return err
	}
	entry := source{Ats: ats, Token: token, Roles: roles, Alert: req.Alert != nil && *req.Alert}
	if len(posts) > 0 {
		entry.Company = &posts[0].Company
	}
	err = s.editSources(ctx, u.ID, func(tx pgx.Tx, boards []source) ([]source, error) {
		if old := req.Replace; old != nil {
			boards = slices.DeleteFunc(boards, func(b source) bool { return b.Ats == old.Ats && b.Token == old.Token })
			if _, err := tx.Exec(ctx, `DELETE FROM source_checks WHERE user_id=$1 AND ats=$2 AND token=$3`, u.ID, old.Ats, old.Token); err != nil {
				return nil, err
			}
		}
		i := slices.IndexFunc(boards, func(b source) bool { return b.Ats == ats && b.Token == token })
		if i < 0 {
			boards = append(boards, entry)
		} else {
			boards[i] = entry
		}
		_, err := s.queue.Enqueue(ctx, tx, u.ID, "discovery", nil)
		return boards, err
	})
	if err != nil {
		return err
	}
	s.queue.Wake()
	var reply apigen.AddedSource
	reply.Source.Ats = apigen.BoardPlatform(ats)
	reply.Source.Token = token
	reply.Source.Company = entry.Company
	reply.Jobs = int32(len(posts))
	httpx.WriteJSON(w, 201, reply)
	return nil
}
func (s *Service) update(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.UpdateSourceRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	roles, err := cleanRoles(req.Roles)
	if err != nil {
		return err
	}
	err = s.editSources(r.Context(), u.ID, func(_ pgx.Tx, boards []source) ([]source, error) {
		for i := range boards {
			if boards[i].Ats == req.Ats && boards[i].Token == req.Token {
				if req.Alert != nil {
					boards[i].Alert = *req.Alert
				}
				if req.Roles != nil {
					boards[i].Roles = roles
				}
				return boards, nil
			}
		}
		return nil, apperr.ErrNotFound
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}
