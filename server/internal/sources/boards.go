// Package sources watches public ATS boards and reconciles their listings with the inbox.
package sources

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"
	"unicode"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

// Service fetches boards and reconciles complete listings. The base URLs can be
// replaced before serving requests; pasted links supply board tokens, never hosts.
type Service struct {
	GreenhouseBaseURL, LeverBaseURL, AshbyBaseURL string
	db                                            *pgxpool.Pool
	log                                           *events.Log
	queue                                         *work.Queue
	client                                        *http.Client
}

// New uses the providers' public APIs. No adapter requires a credential.
func New(db *pgxpool.Pool, log *events.Log, queue *work.Queue) *Service {
	return &Service{
		GreenhouseBaseURL: "https://boards-api.greenhouse.io",
		LeverBaseURL:      "https://api.lever.co",
		AshbyBaseURL:      "https://api.ashbyhq.com",
		db:                db, log: log, queue: queue,
		client: &http.Client{Timeout: 20 * time.Second, CheckRedirect: func(req *http.Request, via []*http.Request) error {
			if len(via) >= 10 || req.URL.Host != via[0].URL.Host || req.URL.Scheme != via[0].URL.Scheme {
				return http.ErrUseLastResponse
			}
			return nil
		}},
	}
}

func parseBoard(link string) (ats, token string) {
	for _, board := range [...]struct{ host, ats string }{{"boards.greenhouse.io/", "greenhouse"}, {"job-boards.greenhouse.io/", "greenhouse"}, {"jobs.lever.co/", "lever"}, {"jobs.ashbyhq.com/", "ashby"}} {
		if _, rest, ok := strings.Cut(link, board.host); ok {
			token, _, _ = strings.Cut(rest, "/")
			if token != "" {
				return board.ats, token
			}
		}
	}
	return "", ""
}

type httpStatusError struct {
	code   int
	status string
}

func (e httpStatusError) Error() string { return "HTTP " + e.status }

// getJSON reads the entire bounded response before decoding; a truncated list must
// never be mistaken for a complete one when deciding whether roles closed.
func (s *Service) getJSON(ctx context.Context, endpoint string, dst any) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return err
	}
	resp, err := s.client.Do(req)
	if err != nil {
		return apperr.UpstreamErr(endpoint, err)
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return apperr.UpstreamErr(endpoint, httpStatusError{resp.StatusCode, resp.Status})
	}
	const maxBytes = 16 << 20
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxBytes+1))
	if err == nil && len(body) > maxBytes {
		err = fmt.Errorf("board exceeds %d bytes", maxBytes)
	}
	if err == nil {
		err = json.Unmarshal(body, dst)
	}
	if err != nil {
		return apperr.UpstreamErr(endpoint, err)
	}
	return nil
}

func (s *Service) fetch(ctx context.Context, ats, token string) ([]jobs.Posting, error) {
	segment := url.PathEscape(token)
	var posts []jobs.Posting
	switch ats {
	case "greenhouse":
		var board struct {
			Name *string
			Jobs []struct {
				ID             *uint64
				Title, Content string
				Company        *string `json:"company_name"`
				Location       struct{ Name string }
				URL            string `json:"absolute_url"`
			}
		}
		if err := s.getJSON(ctx, s.GreenhouseBaseURL+"/v1/boards/"+segment+"/jobs?content=true", &board); err != nil {
			return nil, err
		}
		if board.Jobs == nil {
			return nil, apperr.UpstreamErr("greenhouse board", fmt.Errorf("missing jobs list"))
		}
		posts = make([]jobs.Posting, 0, len(board.Jobs))
		for _, p := range board.Jobs {
			if p.Title == "" {
				return nil, apperr.UpstreamErr("greenhouse board", fmt.Errorf("posting without a title"))
			}
			company := token
			if board.Name != nil {
				company = *board.Name
			}
			if p.Company != nil {
				company = *p.Company
			}
			var id string
			if p.ID != nil {
				id = strconv.FormatUint(*p.ID, 10)
			}
			posts = append(posts, jobs.Posting{Source: ats, ExternalID: id, Title: p.Title, Company: company, Location: p.Location.Name, URL: p.URL, Description: plainText(p.Content)})
		}
	case "lever":
		var listing []struct {
			ID, Text, DescriptionPlain, AdditionalPlain, HostedURL string
			Categories                                             struct{ Location string }
		}
		if err := s.getJSON(ctx, s.LeverBaseURL+"/v0/postings/"+segment+"?mode=json", &listing); err != nil {
			return nil, err
		}
		if listing == nil {
			return nil, apperr.UpstreamErr("lever board", fmt.Errorf("missing postings list"))
		}
		posts = make([]jobs.Posting, 0, len(listing))
		for _, p := range listing {
			if p.Text == "" {
				return nil, apperr.UpstreamErr("lever board", fmt.Errorf("posting without a title"))
			}
			posts = append(posts, jobs.Posting{Source: ats, ExternalID: p.ID, Title: p.Text, Company: token, Location: p.Categories.Location, URL: p.HostedURL, Description: p.DescriptionPlain + "\n" + p.AdditionalPlain})
		}
	case "ashby":
		var board struct {
			Jobs []struct {
				ID, Title, Location, JobURL, DescriptionPlain string
				OrganizationName                              *string
			}
		}
		if err := s.getJSON(ctx, s.AshbyBaseURL+"/posting-api/job-board/"+segment, &board); err != nil {
			return nil, err
		}
		if board.Jobs == nil {
			return nil, apperr.UpstreamErr("ashby board", fmt.Errorf("missing jobs list"))
		}
		posts = make([]jobs.Posting, 0, len(board.Jobs))
		for _, p := range board.Jobs {
			if p.Title == "" {
				return nil, apperr.UpstreamErr("ashby board", fmt.Errorf("posting without a title"))
			}
			company := token
			if p.OrganizationName != nil {
				company = *p.OrganizationName
			}
			posts = append(posts, jobs.Posting{Source: ats, ExternalID: p.ID, Title: p.Title, Company: company, Location: p.Location, URL: p.JobURL, Description: p.DescriptionPlain})
		}
	default:
		return nil, apperr.Invalid("unknown ats %s", ats)
	}
	return posts, nil
}

func plainText(html string) string {
	var out strings.Builder
	inTag, space := false, false
	n := 0
	for _, r := range html {
		switch {
		case r == '<':
			inTag = true
			continue
		case r == '>':
			inTag = false
			r = ' '
		case inTag:
			continue
		case unicode.IsSpace(r):
			r = ' '
		}
		if r == ' ' && space {
			continue
		}
		space = r == ' '
		out.WriteRune(r)
		n++
		if n == 20_000 {
			break
		}
	}
	return out.String()
}
