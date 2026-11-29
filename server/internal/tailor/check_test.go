package tailor

import (
	"reflect"
	"testing"
)

func fact(id int64, kind, text string) Fact { return Fact{ID: id, Kind: kind, Text: text} }

func bulletOf(id, role int64, text string) Fact {
	return Fact{ID: id, Kind: "bullet", Text: text, Role: role}
}

func kopiRole(id int64) Fact {
	return Fact{ID: id, Kind: "role", Text: "Data Analyst, Kopi Studio", Org: "Kopi Studio", Title: "Data Analyst", Dates: "2021 to 2024"}
}

func line(text string, ids ...int64) Line { return Line{Text: text, FactIDs: ids} }

func experience(lines ...Line) CV {
	return CV{Sections: []Section{{Heading: "Experience", Lines: lines}}}
}

func kept(cv CV) []string {
	var out []string
	for _, s := range cv.Sections {
		for _, l := range s.Lines {
			out = append(out, l.Text)
		}
	}
	return out
}

// why is each removed line's reason with its detail, e.g. "name kubernetes".
func why(removed []Removed) []string {
	var out []string
	for _, r := range removed {
		s := string(r.Reason)
		if r.Detail != "" {
			s += " " + r.Detail
		}
		out = append(out, s)
	}
	return out
}

func eq[T any](t *testing.T, got, want T, what string) {
	t.Helper()
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("%s: got %#v, want %#v", what, got, want)
	}
}

// eachAlone is the reasons for each line checked alone against facts and reqs.
func eachAlone(facts []Fact, reqs []Requirement, cases ...Line) [][]string {
	var out [][]string
	for _, l := range cases {
		_, removed := Check(experience(l), facts, reqs)
		out = append(out, why(removed))
	}
	return out
}

func gapsOf(texts ...string) []Requirement {
	var out []Requirement
	for _, t := range texts {
		out = append(out, Requirement{Text: t})
	}
	return out
}

func TestLineWithoutFactsIsRemoved(t *testing.T) {
	out, removed := Check(experience(line("Wrote SQL")), []Fact{fact(1, "skill", "SQL")}, nil)
	eq(t, len(out.Sections), 0, "sections")
	eq(t, why(removed), []string{"no_facts"}, "reasons")
	eq(t, removed[0].Text, "Wrote SQL", "text")
}

func TestUnknownIDIsRemoved(t *testing.T) {
	_, removed := Check(experience(line("SQL", 1, 9)), []Fact{fact(1, "skill", "SQL")}, nil)
	eq(t, why(removed), []string{"unknown_fact 9"}, "reasons")
}

func TestInventedNumberIsRemoved(t *testing.T) {
	facts := []Fact{fact(1, "told", "Cut report time by 30%")}
	out, removed := Check(experience(line("Cut report time by 45%", 1), line("Cut report time by 30%", 1)), facts, nil)
	eq(t, kept(out), []string{"Cut report time by 30%"}, "kept")
	eq(t, why(removed), []string{"number 45%"}, "reasons")
}

func TestInjectedToolIsRemoved(t *testing.T) {
	facts := []Fact{fact(1, "told", "Built dashboards in Looker")}
	out, removed := Check(experience(line("Built dashboards in Looker and Kubernetes", 1), line("Built dashboards in Looker.", 1)), facts, nil)
	eq(t, kept(out), []string{"Built dashboards in Looker."}, "kept")
	eq(t, why(removed), []string{"name kubernetes"}, "reasons")
}

func TestKnownSkillNotCitedIsRemoved(t *testing.T) {
	facts := []Fact{fact(1, "told", "Built dashboards in Looker"), fact(2, "skill", "Tableau")}
	out, removed := Check(experience(
		line("Built dashboards in Looker and tableau", 1),
		line("Built dashboards in Looker and tableau", 1, 2),
	), facts, nil)
	eq(t, kept(out), []string{"Built dashboards in Looker and tableau"}, "kept")
	eq(t, why(removed), []string{"name tableau"}, "reasons")
}

func TestNotTrueFactBlocksLine(t *testing.T) {
	facts := []Fact{fact(1, "told", "Ran kubernetes clusters"), fact(2, "not_true", "Kubernetes")}
	out, removed := Check(experience(line("Ran kubernetes clusters", 1), line("Cited the negative fact", 2)), facts, nil)
	eq(t, len(out.Sections), 0, "sections")
	eq(t, why(removed), []string{"not_true_fact 2", "not_true_fact 2"}, "reasons")
}

func TestBulletLineMayNameItsRoleOrg(t *testing.T) {
	facts := []Fact{kopiRole(1), bulletOf(2, 1, "Built dashboards in Looker")}
	out, removed := Check(experience(
		line("Built Looker dashboards at Kopi Studio, 2021", 2),
		line("Built Looker dashboards at Acme", 2),
	), facts, nil)
	eq(t, kept(out), []string{"Built Looker dashboards at Kopi Studio, 2021"}, "kept")
	eq(t, why(removed), []string{"name acme"}, "reasons")
}

func TestNameTokenRules(t *testing.T) {
	facts := []Fact{fact(1, "told", "Built dashboards in Looker")}
	for text, want := range map[string][]string{
		"Built Looker's dashboards":          nil,
		"Built Looker, dashboards":           nil,
		"Built dashboards in Looker":         nil,
		"dbtCloud dashboards in Looker":      {"name dbtcloud"},
		"built node.js dashboards in Looker": {"name node js"},
		"Built ci/cd dashboards in Looker":   {"name ci cd"},
	} {
		_, removed := Check(experience(line(text, 1)), facts, nil)
		eq(t, why(removed), want, text)
	}
}

func TestRewordedLineStaysAndIsMarkedReworded(t *testing.T) {
	facts := []Fact{fact(1, "told", "Built dashboards in Looker")}
	out, removed := Check(experience(line("Looker dashboards, built end to end", 1)), facts, nil)
	eq(t, len(removed), 0, "removed")
	eq(t, LineChanges(out, facts), [][]Change{{}, {Reworded}}, "changes")
}

func TestMovedLineIsMarkedMoved(t *testing.T) {
	facts := []Fact{kopiRole(1), bulletOf(2, 1, "Built dashboards in Looker"), bulletOf(3, 1, "Wrote SQL reports")}
	cv := experience(line("Data Analyst, Kopi Studio", 1), line("Wrote SQL reports", 3), line("Built dashboards in Looker", 2))
	eq(t, LineChanges(cv, facts), [][]Change{{}, {Same, Moved, Moved}}, "changes")
}

func TestEmptySectionIsDropped(t *testing.T) {
	cv := CV{
		Summary:  []Line{line("Invented")},
		Sections: []Section{{Heading: "Skills", Lines: []Line{line("SQL", 1)}}, {Heading: "Awards", Lines: []Line{line("Award")}}},
	}
	out, removed := Check(cv, []Fact{fact(1, "skill", "SQL")}, nil)
	eq(t, len(out.Summary), 0, "summary")
	eq(t, len(out.Sections), 1, "sections")
	eq(t, out.Sections[0].Heading, "Skills", "heading")
	eq(t, len(removed), 2, "removed")
}

func TestRemoveLinesMarksVerifier(t *testing.T) {
	out, removed := RemoveLines(experience(line("A", 1), line("B", 1)), []string{"B"})
	eq(t, kept(out), []string{"A"}, "kept")
	eq(t, why(removed), []string{"verifier"}, "reasons")
}

func TestRequirementGapIgnoresUnknownIDs(t *testing.T) {
	facts := []Fact{fact(1, "skill", "SQL")}
	for _, c := range []struct {
		ids []int64
		gap bool
	}{{nil, true}, {[]int64{7}, true}, {[]int64{1, 7}, false}} {
		r := Requirement{Text: "SQL", CoveredBy: c.ids}
		eq(t, r.isGap(facts), c.gap, "gap")
	}
}

func TestOpenGapsSkipAnswered(t *testing.T) {
	facts := []Fact{fact(1, "told", "Used dbt daily for two years"), fact(2, "not_true", "Kubernetes")}
	open := OpenGaps(gapsOf("dbt", "Kubernetes", "Airflow"), facts)
	eq(t, open, gapsOf("Airflow"), "open")
}

func TestToldAnswerCoversItsRequirement(t *testing.T) {
	facts := []Fact{{ID: 1, Kind: "told", Text: "Two years, daily", Answers: "Airflow"}}
	eq(t, len(OpenGaps(gapsOf("Airflow"), facts)), 0, "open")
}

// twoJobs: role 1 at Kopi Studio with bullet 3; role 2 at Acme with bullet 4.
func twoJobs() []Fact {
	return []Fact{
		kopiRole(1),
		{ID: 2, Kind: "role", Text: "Data Analyst, Acme", Org: "Acme", Title: "Data Analyst", Dates: "2019 to 2021"},
		bulletOf(3, 1, "Built weekly sales dashboards"),
		bulletOf(4, 2, "Cleaned the billing data"),
	}
}

func TestBulletUnderWrongRoleIsRemoved(t *testing.T) {
	out, removed := Check(experience(
		line("Data Analyst, Acme", 2), line("Built weekly sales dashboards", 3), line("Cleaned the billing data", 4),
	), twoJobs(), nil)
	eq(t, kept(out), []string{"Data Analyst, Acme", "Cleaned the billing data"}, "kept")
	eq(t, why(removed), []string{"misplaced"}, "reasons")
	eq(t, removed[0].Text, "Built weekly sales dashboards", "text")
}

func TestBulletAfterItsRoleIsKept(t *testing.T) {
	out, removed := Check(experience(
		line("Data Analyst, Kopi Studio", 1), line("Built weekly sales dashboards", 3),
		line("Data Analyst, Acme", 2), line("Cleaned the billing data", 4),
	), twoJobs(), nil)
	eq(t, len(kept(out)), 4, "kept")
	eq(t, len(removed), 0, "removed")
}

func TestBulletsWithoutAnyRoleLinesAreKept(t *testing.T) {
	out, removed := Check(experience(line("Built weekly sales dashboards", 3), line("Cleaned the billing data", 4)), twoJobs(), nil)
	eq(t, len(kept(out)), 2, "kept")
	eq(t, len(removed), 0, "removed")
}

func TestRemovedRoleLineTakesItsBullets(t *testing.T) {
	lines := []Line{
		line("Data Analyst, Acme", 2), line("Cleaned the billing data", 4),
		line("Data Analyst, Kopi Studio, 2015", 1), line("Built weekly sales dashboards", 3),
	}
	out, removed := Check(experience(lines...), twoJobs(), nil)
	eq(t, kept(out), []string{"Data Analyst, Acme", "Cleaned the billing data"}, "kept")
	eq(t, why(removed), []string{"number 2015", "misplaced"}, "reasons")
	// Every role line failing does not make its bullets exempt.
	out, _ = Check(experience(lines[2:]...), twoJobs(), nil)
	eq(t, len(out.Sections), 0, "sections")
}

func TestRecheckMarksLinesOfDeletedFactsOutdated(t *testing.T) {
	facts := []Fact{fact(1, "contact", "Sari"), fact(2, "skill", "SQL"), fact(3, "skill", "Looker")}
	saved := Result{
		Requirements: []Requirement{{Text: "SQL", CoveredBy: []int64{2}}, {Text: "Looker", CoveredBy: []int64{3}}},
		CV:           CV{Sections: []Section{{Heading: "Skills", Lines: []Line{line("SQL", 2), line("Looker", 3)}}}},
		Removed:      []Removed{{Text: "Kubernetes", Reason: Name, Detail: "kubernetes"}},
	}
	now := saved.Recheck(facts[:2])
	eq(t, kept(now.CV), []string{"SQL"}, "kept")
	eq(t, why(now.Removed), []string{"name kubernetes", "outdated"}, "removed")
	eq(t, now.Gaps, []Requirement{{Text: "Looker", CoveredBy: []int64{3}}}, "gaps")
	eq(t, now.Proofs, 1, "proofs")
	// A contact fact is never citable, even when a saved line names it.
	saved.CV.Sections[0].Lines = []Line{line("Sari", 1)}
	eq(t, why(saved.Recheck(facts).Removed)[1:], []string{"outdated"}, "contact")
}

// Bypasses found in review of the Rust engine.

func TestOneWordSkillLineIsChecked(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "skill", "SQL")}, nil,
		line("Kubernetes", 1), line("Kubernetes-certified analyst", 1), line("Kubernetes and SQL", 1), line("SQL", 1))
	eq(t, got, [][]string{{"name kubernetes"}, {"name kubernetes certified"}, {"name kubernetes"}, nil}, "reasons")
}

func TestLeadVerbFirstWordIsOK(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "SQL reporting for finance")}, nil,
		line("Led SQL reporting for finance", 1), line("Managed SQL reporting", 1), line("The SQL reporting for finance", 1),
		line("Owned SQL reporting", 1), line("Seasoned SQL reporting", 1))
	eq(t, got, [][]string{nil, nil, nil, nil, {"name seasoned"}}, "reasons")
}

func TestCSharpDoesNotSupportCPlusPlus(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "skill", "C#")}, nil,
		line("Wrote C# services", 1), line("Wrote C++ services", 1), line("Wrote C services", 1))
	eq(t, got, [][]string{nil, {"name c++"}, {"name c"}}, "reasons")
}

func TestSpelledNumberIsRemoved(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Cut report time by 30%"), fact(2, "skill", "SQL")}, nil,
		line("Cut report time by forty-five percent", 1), line("Used SQL for ten years", 2), line("Cut report time by 30%", 1))
	eq(t, got, [][]string{{"number forty"}, {"number ten"}, nil}, "reasons")
}

func TestTripledIsRemoved(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Grew weekly signups")}, nil,
		line("Tripled weekly signups", 1), line("Grew weekly signups, doubled", 1), line("Grew weekly signups", 1))
	eq(t, got, [][]string{{"number Tripled"}, {"number doubled"}, nil}, "reasons")
}

func TestNotTrueAnswersRewordedRequirement(t *testing.T) {
	open := OpenGaps(gapsOf("Kubernetes in production", "Terraform"), []Fact{fact(1, "not_true", "Experience with Kubernetes")})
	eq(t, open, gapsOf("Terraform"), "open")
}

func TestNotTruePhraseBlocksLowercaseLine(t *testing.T) {
	facts := []Fact{fact(1, "told", "Built dashboards in Looker"), fact(2, "not_true", "Experience with Kubernetes operators")}
	got := eachAlone(facts, nil, line("built dashboards in looker with kubernetes operators", 1), line("built dashboards in looker", 1))
	eq(t, got, [][]string{{"not_true_fact 2"}, nil}, "reasons")
}

func TestRequirementWordNotInCitedFactsIsRemoved(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Built dashboards in Looker")}, gapsOf("Experience with Terraform"),
		line("built dashboards in looker and terraform", 1), line("built dashboards in looker with experience", 1))
	eq(t, got, [][]string{{"name terraform"}, nil}, "reasons")
}

func TestFunctionWordsInRequirementsDoNotRemoveLines(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Built Looker dashboards used by the sales team")},
		gapsOf("Ability to build dashboards", "You will work with stakeholders to turn data into insights"),
		line("Built Looker dashboards to track sales pipeline", 1))
	eq(t, got, [][]string{nil}, "reasons")
}

func TestSummaryAdjectiveFirstWordIsOK(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "summary", "Data analyst working in SQL")}, nil,
		line("Senior data analyst working in SQL", 1), line("Results-driven data analyst working in SQL", 1),
		line("Seasoned data analyst working in SQL", 1))
	eq(t, got, [][]string{nil, nil, {"name seasoned"}}, "reasons")
}

func TestPluralNumberWordsAreRemoved(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Built a dashboard used by the sales team")}, nil,
		line("Built a dashboard used by millions of users", 1), line("Built a dashboard used by the sales team, halved", 1),
		line("Built a dashboard used by the sales team tenfold", 1))
	eq(t, got, [][]string{{"number millions"}, {"number halved"}, {"number tenfold"}}, "reasons")
}

func TestOneOfTheIsOK(t *testing.T) {
	got := eachAlone([]Fact{fact(1, "told", "Built the main sales dashboard")}, nil, line("Built one of the main sales dashboards", 1))
	eq(t, got, [][]string{nil}, "reasons")
}
