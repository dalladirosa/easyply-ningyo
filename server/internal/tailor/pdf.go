package tailor

import (
	_ "embed"
	"errors"
	"strings"

	"github.com/signintech/gopdf"
)

//go:embed fonts/DMSans-Regular.ttf
var regularTTF []byte

//go:embed fonts/DMSans-Bold.ttf
var boldTTF []byte

const (
	ptPerMM    = 72.0 / 25.4
	marginPt   = 20 * ptPerMM
	lineHeight = 1.3
	namePt     = 18.0
	contactPt  = 9.5
	headingPt  = 11.0
	bodyPt     = 10.0
	sectionGap = 8.0
	bullet     = "\u2022 "
)

// ErrUnsupportedCharacters: some text has characters the CV font has no glyph for.
var ErrUnsupportedCharacters = errors.New("the CV has characters its font cannot show (such as emoji or CJK)")

// page is the drawing cursor: y is the last baseline, from the page top.
type page struct {
	pdf     *gopdf.GoPdf
	y       float64
	missing bool
	width   float64
	bottom  float64
}

func (p *page) font(family string, size float64) error { return p.pdf.SetFont(family, "", size) }

func (p *page) newPage() {
	p.pdf.AddPage()
	p.y = marginPt
}

func (p *page) measure(text string) float64 {
	w, err := p.pdf.MeasureTextWidth(text)
	if err != nil {
		p.missing = true
	}
	return w
}

// wrap is a greedy word wrap into lines no wider than the text column, in the current
// font. A word wider than the column starts on the current line, so a lone bullet is not
// stranded, and is broken by characters.
func (p *page) wrap(text string) []string {
	var lines []string
	current := ""
	for _, word := range strings.Fields(text) {
		joined := word
		if current != "" {
			joined = current + " " + word
		}
		switch {
		case p.measure(joined) <= p.width:
			current = joined
		case p.measure(word) > p.width:
			current = ""
			for _, r := range joined {
				next := current + string(r)
				if current != "" && p.measure(next) > p.width {
					lines = append(lines, current)
					next = string(r)
				}
				current = next
			}
		default:
			lines = append(lines, current)
			current = word
		}
	}
	if current != "" || len(lines) == 0 {
		lines = append(lines, current)
	}
	return lines
}

// lines draws text wrapped in the given face, breaking to a new page at the bottom margin.
func (p *page) lines(text, family string, size float64) error {
	if err := p.font(family, size); err != nil {
		return err
	}
	step := size * lineHeight
	for _, l := range p.wrap(text) {
		if p.y+step > p.bottom {
			p.newPage()
		}
		p.y += step
		p.pdf.SetXY(marginPt, p.y)
		if err := p.pdf.Text(l); err != nil {
			return err
		}
	}
	return nil
}

func (p *page) section(heading string, lines []Line, bullets bool) error {
	p.y += sectionGap
	if err := p.lines(heading, "bold", headingPt); err != nil {
		return err
	}
	prefix := ""
	if bullets {
		prefix = bullet
	}
	for _, l := range lines {
		if err := p.lines(prefix+l.Text, "regular", bodyPt); err != nil {
			return err
		}
	}
	return nil
}

// RenderPDF draws a single-column, text-only A4 CV. The header is the first contact fact
// (the name) over the other contact facts; only Experience lines get bullets.
func RenderPDF(cv CV, contact []Fact) ([]byte, error) {
	pdf := &gopdf.GoPdf{}
	size := *gopdf.PageSizeA4
	pdf.Start(gopdf.Config{PageSize: size, Unit: gopdf.UnitPT})
	pdf.SetInfo(gopdf.PdfInfo{Title: "CV"})
	p := &page{pdf: pdf, width: size.W - 2*marginPt, bottom: size.H - marginPt}
	notFound := gopdf.TtfOption{OnGlyphNotFound: func(rune) { p.missing = true }, OnGlyphNotFoundSubstitute: gopdf.DefaultOnGlyphNotFoundSubstitute}
	if err := pdf.AddTTFFontDataWithOption("regular", regularTTF, notFound); err != nil {
		return nil, err
	}
	if err := pdf.AddTTFFontDataWithOption("bold", boldTTF, notFound); err != nil {
		return nil, err
	}
	p.newPage()
	if len(contact) > 0 {
		if err := p.lines(clean(contact[0].Text), "bold", namePt); err != nil {
			return nil, err
		}
		var rest []string
		for _, f := range contact[1:] {
			rest = append(rest, clean(f.Text))
		}
		if len(rest) > 0 {
			if err := p.lines(strings.Join(rest, " | "), "regular", contactPt); err != nil {
				return nil, err
			}
		}
	}
	if len(cv.Summary) > 0 {
		if err := p.section(summary, cv.Summary, false); err != nil {
			return nil, err
		}
	}
	for _, s := range cv.Sections {
		if err := p.section(s.Heading, s.Lines, isExperience(s)); err != nil {
			return nil, err
		}
	}
	if p.missing {
		return nil, ErrUnsupportedCharacters
	}
	return pdf.GetBytesPdf(), nil
}

// Contact is the PDF header's facts in profile order: contact details, then location
// and links.
func Contact(facts []Fact) []Fact {
	var out []Fact
	for _, kind := range [...]string{"contact", "location", "link"} {
		for _, f := range facts {
			if f.Kind == kind {
				out = append(out, f)
			}
		}
	}
	return out
}
