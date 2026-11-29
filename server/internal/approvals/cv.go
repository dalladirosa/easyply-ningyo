package approvals

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/tailor"
)

// tailorCV tailors the profile to the job: the result as package JSON, or why it failed.
// Only a database error or shutdown fails the prepare task; a model failure is recorded.
func (s *service) tailorCV(ctx context.Context, user, title, company, description string) (cv []byte, cvErr *string, err error) {
	facts, err := tailor.LoadFacts(ctx, s.db, user)
	if err != nil {
		return nil, nil, err
	}
	model, err := s.models.ForUser(ctx, user, ai.Primary)
	if err != nil {
		return nil, nil, err
	}
	post := ""
	if strings.TrimSpace(description) != "" {
		post = fmt.Sprintf("%s at %s\n\n%s", title, company, description)
	}
	result, err := tailor.Tailor(ctx, model, post, facts)
	if err != nil {
		if ctx.Err() != nil {
			return nil, nil, ctx.Err()
		}
		msg := tailor.Message(err)
		return nil, &msg, nil
	}
	cv, err = json.Marshal(result)
	return cv, nil, err
}

// latestCV is the latest package's saved tailoring (nil when it has none) and the company.
func latestCV(ctx context.Context, q store.Querier, user, app string) (*tailor.Result, string, error) {
	var raw []byte
	var company string
	err := q.QueryRow(ctx, `SELECT p.cv, j.company FROM applications a JOIN jobs j ON j.id=a.job_id
		LEFT JOIN LATERAL (SELECT cv FROM packages WHERE application_id=a.id ORDER BY version DESC LIMIT 1) p ON true
		WHERE a.id=$1 AND a.user_id=$2`, app, user).Scan(&raw, &company)
	if err != nil {
		return nil, "", err
	}
	saved, err := decodeCV(raw)
	return saved, company, err
}

func decodeCV(raw []byte) (*tailor.Result, error) {
	if raw == nil {
		return nil, nil
	}
	var r tailor.Result
	if err := json.Unmarshal(raw, &r); err != nil {
		return nil, fmt.Errorf("package cv: %w", err)
	}
	return &r, nil
}

// cvView is the saved CV checked again against the profile as it is now.
func cvView(saved *tailor.Result, facts []tailor.Fact, company string) *apigen.TailoredCv {
	now := saved.Recheck(facts)
	lines := func(ls []tailor.Line, changes []tailor.Change) []apigen.CvLine {
		out := make([]apigen.CvLine, len(ls))
		for i, l := range ls {
			out[i] = apigen.CvLine{Text: l.Text, Change: apigen.CvLineChange(changes[i])}
		}
		return out
	}
	v := &apigen.TailoredCv{
		File:     cvFile(company),
		Summary:  lines(now.CV.Summary, now.Changes[0]),
		Sections: make([]apigen.CvSection, len(now.CV.Sections)),
		Gaps:     make([]string, len(now.Gaps)),
		Removed:  make([]apigen.RemovedCvLine, len(now.Removed)),
		Proofs:   now.Proofs,
	}
	for i, s := range now.CV.Sections {
		v.Sections[i] = apigen.CvSection{Heading: apigen.CvSectionHeading(s.Heading), Lines: lines(s.Lines, now.Changes[i+1])}
	}
	for i, g := range now.Gaps {
		v.Gaps[i] = g.Text
	}
	for i, r := range now.Removed {
		v.Removed[i] = apigen.RemovedCvLine{Text: r.Text, Reason: apigen.CvRemovedReason(r.Reason)}
		if r.Detail != "" {
			v.Removed[i].Detail = &r.Detail
		}
	}
	return v
}

// cvFile names the PDF after the company, without characters a file name cannot hold.
func cvFile(company string) string {
	name := strings.Map(func(r rune) rune {
		if r < ' ' || strings.ContainsRune(`/\:*?"<>|`, r) {
			return -1
		}
		return r
	}, strings.TrimSpace(company))
	if name = strings.TrimSpace(name); name == "" {
		return "CV.pdf"
	}
	return "CV - " + name + ".pdf"
}

func (s *service) cvPDF(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx, app := r.Context(), r.PathValue("id")
	saved, company, err := latestCV(ctx, s.db, u.ID, app)
	if err != nil {
		return err
	}
	if saved == nil {
		return apperr.ErrNotFound
	}
	facts, err := tailor.LoadFacts(ctx, s.db, u.ID)
	if err != nil {
		return err
	}
	pdf, err := tailor.RenderPDF(saved.Recheck(facts).CV, tailor.Contact(facts))
	if errors.Is(err, tailor.ErrUnsupportedCharacters) {
		return apperr.Invalid("%v", err)
	}
	if err != nil {
		return err
	}
	w.Header().Set("Content-Type", "application/pdf")
	w.Header().Set("Content-Disposition", "attachment; filename="+strconv.Quote(cvFile(company)))
	w.WriteHeader(http.StatusOK)
	_, err = w.Write(pdf)
	return err
}
