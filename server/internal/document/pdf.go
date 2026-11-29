package document

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
	"unicode/utf8"
)

const maxPDFText = 2 << 20

// cappedOutput closes the subprocess pipe rather than buffering beyond its limit.
// It implements only Write, so io.Copy cannot bypass the cap via bytes.Buffer.ReadFrom.
type cappedOutput struct {
	buf      bytes.Buffer
	limit    int
	exceeded bool
}

func (w *cappedOutput) Write(p []byte) (int, error) {
	if len(p) > w.limit-w.buf.Len() {
		w.exceeded = true
		return 0, errors.New("output too large")
	}
	return w.buf.Write(p)
}

func pdf(ctx context.Context, data []byte) (string, error) {
	path := os.Getenv("PDFTEXT_PATH")
	if path == "" {
		exe, err := os.Executable()
		if err != nil {
			return "", err
		}
		path = filepath.Join(filepath.Dir(exe), "pdftext")
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	var stdout = cappedOutput{limit: maxPDFText}
	var stderr = cappedOutput{limit: 4096}
	cmd := exec.CommandContext(ctx, path)
	cmd.Stdin = bytes.NewReader(data)
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	if ctx.Err() != nil {
		return "", fmt.Errorf("pdf extractor: %w", ctx.Err())
	}
	if stdout.exceeded {
		return "", apperr.Invalid("pdf text exceeds 2 MiB")
	}
	if err != nil {
		var exit *exec.ExitError
		if !errors.As(err, &exit) {
			return "", fmt.Errorf("pdf extractor: %w", err)
		}
		msg := strings.TrimSpace(stderr.buf.String())
		if msg == "" {
			msg = "pdf extractor failed"
		}
		return "", apperr.Invalid("%s", msg)
	}
	if !utf8.Valid(stdout.buf.Bytes()) {
		return "", apperr.Invalid("pdf extractor returned invalid UTF-8")
	}
	text := stdout.buf.String()
	if strings.TrimSpace(text) == "" {
		return "", apperr.Invalid("pdf has no selectable text")
	}
	return text, nil
}
