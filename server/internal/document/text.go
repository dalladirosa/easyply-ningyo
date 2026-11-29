// Package document extracts selectable text from uploaded PDF, DOCX and UTF-8 files.
package document

import (
	"context"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"strings"
	"unicode/utf8"
)

// Text dispatches by stored media type. Unrecognized types are treated as plain
// text, but invalid UTF-8 is never silently replaced in an extraction prompt.
func Text(ctx context.Context, contentType string, data []byte) (string, error) {
	switch {
	case contentType == "application/pdf":
		return pdf(ctx, data)
	case strings.Contains(contentType, "wordprocessingml") || strings.HasSuffix(contentType, "docx"):
		return docx(data)
	default:
		if !utf8.Valid(data) {
			return "", apperr.Invalid("document is not utf-8 text")
		}
		return string(data), nil
	}
}
