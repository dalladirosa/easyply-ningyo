package contract

import (
	"bytes"
	"fmt"
	"io"
	"mime"
	"net/http"
	"os"
	"slices"
	"strings"
	"sync"

	"github.com/getkin/kin-openapi/openapi3"
	"github.com/getkin/kin-openapi/openapi3filter"
	"github.com/getkin/kin-openapi/routers"
	"github.com/getkin/kin-openapi/routers/legacy"
)

// Every test client, including the streaming client, shares this observer.
// Keep the original exchange available to the journey assertions on failure.
type contractTransport struct {
	router     routers.Router
	mu         sync.Mutex
	unseen     map[string]bool
	violations []string
}

func newContractTransport() (*contractTransport, error) {
	openapi3filter.RegisterBodyDecoder("text/html", openapi3filter.PlainBodyDecoder)
	spec, err := openapi3.NewLoader().LoadFromFile("../../../api/openapi.yaml")
	if err != nil {
		return nil, err
	}
	router, err := legacy.NewRouter(spec) // also validates the specification
	if err != nil {
		return nil, err
	}
	unseen := make(map[string]bool)
	for path, item := range spec.Paths.Map() {
		for method := range item.Operations() {
			unseen[method+" "+path] = true
		}
	}
	return &contractTransport{router: router, unseen: unseen}, nil
}

func (t *contractTransport) violation(operation, part string, err error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.violations = append(t.violations, fmt.Sprintf("%s: %s: %v", operation, part, err))
}

func (t *contractTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	route, params, err := t.router.FindRoute(req)
	if err != nil {
		t.violation(req.Method+" "+req.URL.Path, "route", err)
		return http.DefaultTransport.RoundTrip(req)
	}
	op := route.Method + " " + route.Path
	t.mu.Lock()
	delete(t.unseen, op)
	t.mu.Unlock()

	// Token validity belongs to the server, not the observer. A malformed or
	// absent credential is an intentional negative request only on a 401.
	options := &openapi3filter.Options{
		AuthenticationFunc:  openapi3filter.NoopAuthenticationFunc,
		SkipSettingDefaults: true, RejectWhenRequestBodyNotSpecified: true,
		IncludeResponseStatus: true,
	}
	input := &openapi3filter.RequestValidationInput{Request: req, Route: route, PathParams: params, Options: options}
	if err := openapi3filter.ValidateRequest(req.Context(), input); err != nil {
		t.violation(op, "request", err)
	}
	resp, err := http.DefaultTransport.RoundTrip(req)
	if err != nil {
		return nil, err
	}
	security := route.Spec.Security
	if route.Operation.Security != nil {
		security = *route.Operation.Security
	}
	if len(security) > 0 && resp.StatusCode != http.StatusUnauthorized {
		token, bearer := strings.CutPrefix(req.Header.Get("Authorization"), "Bearer ")
		if !bearer || strings.TrimSpace(token) == "" {
			t.violation(op, "authentication", fmt.Errorf("missing bearer credential returned %d, want 401", resp.StatusCode))
		}
	}

	// Check explicitly, even for redirects (ValidateResponse exempts some
	// statuses) and streams (ExcludeResponseBody also skips media type checks).
	documented := route.Operation.Responses.Status(resp.StatusCode)
	if documented == nil {
		t.violation(op, "response", fmt.Errorf("undocumented HTTP %d", resp.StatusCode))
		return resp, nil
	}
	content := documented.Value.Content
	if len(content) > 0 {
		ct := resp.Header.Get("Content-Type")
		media, _, err := mime.ParseMediaType(ct)
		if err != nil || content.Get(media) == nil {
			t.violation(op, "response", fmt.Errorf("HTTP %d unexpected Content-Type %q", resp.StatusCode, ct))
			return resp, nil
		}
		schema := content.Get(media).Schema
		options.ExcludeResponseBody = media == "text/event-stream" || (schema != nil && schema.Value.Format == "binary")
	} else if resp.Body != http.NoBody {
		// No representation is documented (e.g. a bodyless 202).
		body, err := io.ReadAll(resp.Body)
		resp.Body.Close()
		if err != nil || len(body) != 0 {
			t.violation(op, "response", fmt.Errorf("HTTP %d expected empty body, read %d bytes (error: %v)", resp.StatusCode, len(body), err))
		}
		resp.Body = io.NopCloser(bytes.NewReader(body))
	}
	out := &openapi3filter.ResponseValidationInput{RequestValidationInput: input, Status: resp.StatusCode, Header: resp.Header, Body: resp.Body, Options: options}
	if err := openapi3filter.ValidateResponse(req.Context(), out); err != nil {
		t.violation(op, fmt.Sprintf("HTTP %d response", resp.StatusCode), err)
	}
	if out.Body != nil {
		resp.Body = out.Body // kin-openapi restores any body that it consumed
	}
	return resp, nil
}

func (t *contractTransport) report() bool {
	var missing []string
	for operation := range t.unseen {
		missing = append(missing, operation)
	}
	slices.Sort(missing)
	fmt.Fprintf(os.Stderr, "OpenAPI operations not exercised (%d):\n", len(missing))
	for _, operation := range missing {
		fmt.Fprintln(os.Stderr, "  "+operation)
	}
	fmt.Fprintf(os.Stderr, "OpenAPI violations: %d\n", len(t.violations))
	slices.Sort(t.violations)
	for _, violation := range slices.Compact(t.violations) {
		fmt.Fprintln(os.Stderr, "  "+violation)
	}
	return len(t.violations) == 0
}
