package document

import (
	"archive/zip"
	"bytes"
	"fmt"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

func TestPlainText(t *testing.T) {
	got, err := Text(t.Context(), "application/octet-stream", []byte("Résumé\n"))
	if err != nil || got != "Résumé\n" {
		t.Fatalf("%q, %v", got, err)
	}
	if _, err := Text(t.Context(), "text/plain", []byte{0xff}); err == nil {
		t.Fatal("invalid UTF-8 accepted")
	}
}

func zipped(t *testing.T, files map[string]string) []byte {
	t.Helper()
	var buf bytes.Buffer
	w := zip.NewWriter(&buf)
	for name, s := range files {
		f, err := w.Create(name)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := f.Write([]byte(s)); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestDocx(t *testing.T) {
	const ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
	xml := `<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
 <w:p><w:r><w:t>A &amp; </w:t></w:r><w:r><w:t>B</w:t></w:r></w:p>
 <w:p><w:r><w:t>second</w:t><w:tab/><w:t>row</w:t></w:r></w:p></w:body></w:document>`
	got, err := Text(t.Context(), ct, zipped(t, map[string]string{"word/document.xml": xml, "word/header1.xml": "ignore me"}))
	if err != nil || got != "A & B\nsecond\trow" {
		t.Fatalf("text=%q err=%v", got, err)
	}
	for _, files := range []map[string]string{{"word/header1.xml": xml}, {"word/document.xml": "<unclosed>"}, {"word/document.xml": strings.Repeat(" ", maxDocumentXML+1)}} {
		if _, err := Text(t.Context(), ct, zipped(t, files)); err == nil {
			t.Fatal("invalid DOCX accepted")
		}
	}
}

// onePagePDF writes a valid cross-reference table without an external PDF generator.
func onePagePDF(text string) []byte {
	stream := "BT /F1 14 Tf 20 100 Td (" + text + ") Tj ET\n"
	objects := []string{
		"<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
		"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
		"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>", fmt.Sprintf("<< /Length %d >>\nstream\n%sendstream", len(stream), stream)}
	var b bytes.Buffer
	b.WriteString("%PDF-1.4\n")
	var offsets []int
	for i, o := range objects {
		offsets = append(offsets, b.Len())
		fmt.Fprintf(&b, "%d 0 obj\n%s\nendobj\n", i+1, o)
	}
	xref := b.Len()
	fmt.Fprintf(&b, "xref\n0 %d\n0000000000 65535 f \n", len(objects)+1)
	for _, offset := range offsets {
		fmt.Fprintf(&b, "%010d 00000 n \n", offset)
	}
	fmt.Fprintf(&b, "trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n", len(objects)+1, xref)
	return b.Bytes()
}

func TestPDFKit(t *testing.T) {
	if _, err := exec.LookPath("swiftc"); err != nil || runtime.GOOS != "darwin" {
		t.Skip("PDFKit helper needs macOS and the Swift compiler")
	}
	root, err := filepath.Abs("../../..")
	if err != nil {
		t.Fatal(err)
	}
	cmd := exec.CommandContext(t.Context(), filepath.Join(root, "scripts/build-pdftext.sh"))
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("build helper: %v: %s", err, out)
	}
	t.Setenv("PDFTEXT_PATH", filepath.Join(root, "target/pdftext"))
	got, err := Text(t.Context(), "application/pdf", onePagePDF("A selectable sentence"))
	if err != nil || strings.TrimSpace(got) != "A selectable sentence" {
		t.Fatalf("text=%q err=%v", got, err)
	}
	_, err = Text(t.Context(), "application/pdf", onePagePDF(""))
	if err == nil || err.Error() != "validation: pdf has no selectable text" {
		t.Fatalf("blank PDF: %v", err)
	}
	if _, err = Text(t.Context(), "application/pdf", []byte("not a PDF")); err == nil {
		t.Fatal("invalid PDF accepted")
	}
}
