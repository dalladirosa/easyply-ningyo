package sources

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
)

func TestBoardAdapters(t *testing.T) {
	for _, tc := range []struct {
		ats, path, body string
		want            jobs.Posting
	}{
		{"greenhouse", "/v1/boards/acme/jobs?content=true", `{"name":"Acme Inc","jobs":[{"id":100,"title":"Eng","absolute_url":"https://g/100","location":{"name":"SF"},"content":"<p>Go <b>dev</b></p>"}]}`, jobs.Posting{Source: "greenhouse", ExternalID: "100", Title: "Eng", Company: "Acme Inc", URL: "https://g/100", Location: "SF", Description: " Go dev "}},
		{"lever", "/v0/postings/acme?mode=json", `[{"id":"l-1","text":"Eng","categories":{"location":"Remote"},"hostedUrl":"https://l/1","descriptionPlain":"Go","additionalPlain":"dev"}]`, jobs.Posting{Source: "lever", ExternalID: "l-1", Title: "Eng", Company: "acme", URL: "https://l/1", Location: "Remote", Description: "Go\ndev"}},
		{"ashby", "/posting-api/job-board/acme", `{"jobs":[{"id":"a-1","title":"Eng","organizationName":"Acme","location":"LA","jobUrl":"https://a/1","descriptionPlain":"Go dev"}]}`, jobs.Posting{Source: "ashby", ExternalID: "a-1", Title: "Eng", Company: "Acme", URL: "https://a/1", Location: "LA", Description: "Go dev"}},
	} {
		t.Run(tc.ats, func(t *testing.T) {
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.URL.RequestURI() != tc.path {
					http.NotFound(w, r)
					return
				}
				fmt.Fprint(w, tc.body)
			}))
			defer srv.Close()
			s := New(nil, nil, nil)
			s.GreenhouseBaseURL, s.LeverBaseURL, s.AshbyBaseURL = srv.URL, srv.URL, srv.URL
			posts, err := s.fetch(t.Context(), tc.ats, "acme")
			if err != nil || len(posts) != 1 || posts[0] != tc.want {
				t.Fatalf("postings: %+v, error: %v, want %+v", posts, err, tc.want)
			}
		})
	}
}
