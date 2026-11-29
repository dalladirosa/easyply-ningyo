package contract

import (
	"bytes"
	"reflect"
	"strings"
	"testing"
)

func TestProfileImportDecisionsAndMigrationTombstones(t *testing.T) {
	t.Parallel()
	u := newUser(t, "profile-review")
	path := "/v1/profile/tombstones"
	for range 2 {
		call(t, u, "POST", path, map[string]string{"key": "skills|rust"}).expect(t, 204, "record migration tombstone")
	}
	start := call(t, u, "POST", "/v1/imports", map[string]any{"document_ids": []string{}}).expect(t, 202, "start review")
	path = "/v1/imports/" + str(start.body, "import", "id")
	var candidates []any
	waitFor(t, "extraction before review", func() (bool, any) {
		r := call(t, u, "GET", path, nil).expect(t, 200, "fetch import")
		candidates = list(r.body, "import", "candidates")
		return str(r.body, "import", "status") == "extracted", r.body
	})
	if find(candidates, "text", "Rust") == nil || find(candidates, "text", "Postgres") == nil {
		t.Fatalf("missing fixture skills: %v", candidates)
	}
	for _, c := range candidates {
		decision := "accept"
		if str(c, "text") == "Postgres" {
			decision = "reject"
		}
		call(t, u, "PATCH", path+"/candidates/"+str(c, "id"), map[string]string{"decision": decision}).expect(t, 204, "decide candidate")
	}
	if r := call(t, u, "GET", path, nil).expect(t, 200, "reviewed"); str(r.body, "import", "status") != "reviewed" {
		t.Fatalf("expected reviewed: %s", r.raw)
	}
	applied := call(t, u, "POST", path+"/apply", nil).expect(t, 200, "apply reviewed candidates")
	if get(applied.body, "applied") != float64(len(candidates)-2) {
		t.Fatalf("applied count: %s", applied.raw)
	}
	facts := list(call(t, u, "GET", "/v1/profile/facts", nil).expect(t, 200, "live facts").body, "facts")
	if find(facts, "text", "Rust") != nil || find(facts, "text", "Postgres") != nil {
		t.Fatalf("tombstoned or rejected fact imported: %v", facts)
	}
	call(t, u, "POST", path+"/apply", nil).expect(t, 409, "cannot reapply")
}

func TestProfilePreferencesRoundTrip(t *testing.T) {
	t.Parallel()
	u := newUser(t, "profile-prefs")
	const path = "/v1/preferences"
	if got := call(t, u, "GET", path, nil).expect(t, 200, "unsaved preferences").body; !reflect.DeepEqual(got, map[string]any{}) {
		t.Fatalf("expected {}, got %v", got)
	}
	prefs := map[string]any{"roles": []any{"SRE"}, "locations": []any{"Lyon"}, "remote": "hybrid", "seniority": "senior", "salary_currency": "EUR", "salary_min": float64(80000), "visa_needed": false, "exclusions": []any{"example.com"}, "policy": map[string]any{"paused": true, "custom": []any{true, nil, "v"}}}
	call(t, u, "PUT", path, prefs).expect(t, 204, "save preferences")
	if got := call(t, u, "GET", path, nil).expect(t, 200, "saved preferences").body; !reflect.DeepEqual(got, prefs) {
		t.Fatalf("got %#v want %#v", got, prefs)
	}
	call(t, u, "PUT", path, map[string]any{}).expect(t, 204, "replace with defaults")
	defaults := map[string]any{"roles": []any{}, "locations": []any{}, "remote": "any", "seniority": nil, "salary_currency": nil, "salary_min": nil, "visa_needed": nil, "exclusions": []any{}, "policy": map[string]any{}}
	if got := call(t, u, "GET", path, nil).expect(t, 200, "defaults").body; !reflect.DeepEqual(got, defaults) {
		t.Fatalf("got %#v want %#v", got, defaults)
	}
}

func TestProfileUploadLimit(t *testing.T) {
	t.Parallel()
	u := newUser(t, "profile-size")
	const limit = 10 << 20
	data := bytes.Repeat([]byte{'a'}, limit+1)
	upload(t, u, "largest.txt", "text/plain", data[:limit]).expect(t, 201, "exactly 10 MiB")
	r := upload(t, u, "oversize.txt", "text/plain", data).expect(t, 422, "one byte over limit")
	if str(r.body, "error", "message") != "validation: document over 10MB" {
		t.Fatalf("wrong size error: %s", r.raw)
	}
	if docs := list(call(t, u, "GET", "/v1/documents", nil).expect(t, 200, "stored documents").body, "documents"); len(docs) != 1 || str(docs[0], "filename") != "largest.txt" {
		t.Fatalf("stored documents: %v", docs)
	}
}

func TestProfileFailedImportAndDocumentOwnership(t *testing.T) {
	t.Parallel()
	u, other := newUser(t, "profile-failed"), newUser(t, "profile-other")
	bad := []byte{0xff, 0xfe}
	id := str(upload(t, u, "bad.txt", "text/plain", bad).expect(t, 201, "store original").body, "document", "id")
	renamed := upload(t, u, "renamed.txt", "application/octet-stream", bad).expect(t, 201, "deduplicate")
	if str(renamed.body, "document", "id") != id {
		t.Fatal("re-upload created a second document")
	}
	doc := find(list(call(t, u, "GET", "/v1/documents", nil).expect(t, 200, "metadata").body, "documents"), "id", id)
	if str(doc, "content_type") != "text/plain" || str(doc, "filename") != "renamed.txt" {
		t.Fatalf("re-upload should change only the filename: %v", doc)
	}
	call(t, other, "GET", "/v1/documents/"+id, nil).expect(t, 404, "not owner's download")
	call(t, other, "DELETE", "/v1/documents/"+id, nil).expect(t, 404, "not owner's delete")

	batch := str(call(t, u, "POST", "/v1/imports", map[string]any{"document_ids": []string{id}}).expect(t, 202, "queue invalid text").body, "import", "id")
	path := "/v1/imports/" + batch
	waitFor(t, "import to fail with its extraction error", func() (bool, any) {
		r := call(t, u, "GET", path, nil).expect(t, 200, "failed import")
		if str(r.body, "import", "status") != "failed" {
			return false, r.body
		}
		if str(r.body, "import", "error") != "validation: document is not utf-8 text" || len(list(r.body, "import", "candidates")) != 0 {
			t.Fatalf("failed import: %s", r.raw)
		}
		return true, nil
	})
	call(t, u, "POST", path+"/apply", nil).expect(t, 409, "cannot apply failed import")
}

// An import batch may only read the caller's own documents, and a fact too long for its
// unique key is a 422 rather than a 500.
func TestProfileImportRejectsForeignDocumentsAndOversizeFacts(t *testing.T) {
	t.Parallel()
	u, other := newUser(t, "import-own"), newUser(t, "import-foreign")
	foreign := str(upload(t, other, "cv.txt", "text/plain", []byte("Foreign CV "+randHex(t))).expect(t, 201, "upload").body, "document", "id")
	call(t, u, "POST", "/v1/imports", map[string]any{"document_ids": []string{foreign}}).expect(t, 422, "foreign document")
	call(t, u, "POST", "/v1/imports", map[string]any{"document_ids": []string{"not-a-uuid"}}).expect(t, 422, "malformed document id")
	call(t, u, "POST", "/v1/profile/facts", map[string]any{"kind": "skill", "text": strings.Repeat("go ", 1200)}).expect(t, 422, "oversize fact")
}
