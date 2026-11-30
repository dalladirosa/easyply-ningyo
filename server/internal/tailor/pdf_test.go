package tailor

import (
	"bytes"
	"errors"
	"fmt"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"sync"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/document"
)

var buildHelper sync.Once

// text extracts the PDF's text with the server's own PDFKit helper.
func text(t *testing.T, pdf []byte) string {
	t.Helper()
	if _, err := exec.LookPath("swiftc"); err != nil || runtime.GOOS != "darwin" {
		t.Skip("PDFKit helper needs macOS and the Swift compiler")
	}
	root, err := filepath.Abs("../../..")
	if err != nil {
		t.Fatal(err)
	}
	var out []byte
	buildHelper.Do(func() {
		out, err = exec.Command(filepath.Join(root, "scripts/build-pdftext.sh")).CombinedOutput()
	})
	if err != nil {
		t.Fatalf("build helper: %v: %s", err, out)
	}
	t.Setenv("PDFTEXT_PATH", filepath.Join(root, "target/pdftext"))
	got, err := document.Text(t.Context(), "application/pdf", pdf)
	if err != nil {
		t.Fatal(err)
	}
	return got
}

func render(t *testing.T, cv CV, contact []Fact) []byte {
	t.Helper()
	pdf, err := RenderPDF(cv, contact)
	if err != nil {
		t.Fatal(err)
	}
	return pdf
}

func header() []Fact {
	return []Fact{fact(1, "contact", "Sari Wulandari"), fact(2, "contact", "sari@example.sg")}
}

func sample() CV {
	return CV{
		Summary: []Line{line("Data analyst who builds dashboards", 1)},
		Sections: []Section{
			{Heading: "Experience", Lines: []Line{line("Analyst at Acme, 2021-2024", 1), line("Built weekly reports", 1)}},
			{Heading: "Skills", Lines: []Line{line("SQL", 1), line("Looker", 1)}},
			{Heading: "Education", Lines: []Line{line("BSc Statistics, Universitas Gadjah Mada", 1)}},
		},
	}
}

func pos(t *testing.T, text, needle string) int {
	t.Helper()
	i := strings.Index(text, needle)
	if i < 0 {
		t.Fatalf("missing %q in %q", needle, text)
	}
	return i
}

func TestPDFTextIsExtractableInOrder(t *testing.T) {
	got := text(t, render(t, sample(), header()))
	last := -1
	for _, n := range []string{
		"Sari Wulandari", "sari@example.sg", "Summary", "Data analyst who builds dashboards", "Experience",
		"Analyst at Acme, 2021-2024", "Built weekly reports", "Skills", "Looker", "Education",
		"BSc Statistics, Universitas Gadjah Mada",
	} {
		at := pos(t, got, n)
		if at < last {
			t.Fatalf("%q out of order in %q", n, got)
		}
		last = at
	}
}

func TestEmptySummaryHasNoSummaryHeading(t *testing.T) {
	cv := sample()
	cv.Summary = nil
	if strings.Contains(text(t, render(t, cv, header())), "Summary") {
		t.Fatal("Summary heading without a summary")
	}
}

func TestLongURLAndManyBulletsWrapAndPaginate(t *testing.T) {
	url := "https://example.sg/" + strings.Repeat("path/segment-", 15)
	var lines []Line
	for i := range 40 {
		lines = append(lines, line(fmt.Sprintf("Delivered report number %d: %s", i, strings.Repeat("weekly sales figures and churn ", 3)), 1))
	}
	lines = append(lines[:3], append([]Line{line(url, 1)}, lines[3:]...)...)
	pdf := render(t, CV{Sections: []Section{{Heading: "Experience", Lines: lines}}}, header())
	if pages := len(regexp.MustCompile(`/Type /Page[^s]`).FindAll(pdf, -1)); pages < 2 {
		t.Fatalf("%d pages", pages)
	}
	got := text(t, pdf)
	if !strings.Contains(strings.NewReplacer("\n", "", " ", "").Replace(got), url) || !strings.Contains(got, "Delivered report number 39") {
		t.Fatalf("text: %q", got)
	}
	for _, l := range strings.Split(got, "\n") {
		if len([]rune(l)) > 130 {
			t.Fatalf("line too long: %q", l)
		}
	}
}

func TestIndonesianDiacriticsSurvive(t *testing.T) {
	got := text(t, render(t, CV{Summary: []Line{line("Café Jalan Cikapundung", 1)}}, header()))
	pos(t, got, "Café Jalan Cikapundung")
}

func TestBulletIsNotStrandedBeforeALongURL(t *testing.T) {
	url := "https://example.sg/" + strings.Repeat("x", 150)
	got := text(t, render(t, CV{Sections: []Section{{Heading: "Experience", Lines: []Line{line(url, 1)}}}}, header()))
	for _, l := range strings.Split(got, "\n") {
		if strings.TrimSpace(l) == "\u2022" {
			t.Fatalf("stranded bullet: %q", got)
		}
	}
}

func TestCharactersWithoutGlyphsAreRejected(t *testing.T) {
	for _, c := range []struct {
		cv      CV
		contact []Fact
	}{
		{CV{Summary: []Line{line("Led the team \U0001F680", 1)}}, header()},
		{CV{Summary: []Line{line("Worked at \u682A\u5F0F\u4F1A\u793E", 1)}}, header()},
		{sample(), []Fact{fact(1, "contact", "\u5C71\u7530")}},
	} {
		if _, err := RenderPDF(c.cv, c.contact); !errors.Is(err, ErrUnsupportedCharacters) {
			t.Fatalf("%v: err %v", c, err)
		}
	}
}

func TestOnlyExperienceLinesGetBullets(t *testing.T) {
	if n := strings.Count(text(t, render(t, sample(), header())), "\u2022"); n != 2 {
		t.Fatalf("%d bullets", n)
	}
}

func TestNameOnlyContact(t *testing.T) {
	pos(t, text(t, render(t, sample(), header()[:1])), "Sari Wulandari")
}

func TestFontsAreEmbedded(t *testing.T) {
	if !bytes.Contains(render(t, sample(), header()), []byte("/FontFile2")) {
		t.Fatal("no embedded TrueType font")
	}
}
