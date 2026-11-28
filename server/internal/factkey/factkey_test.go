package factkey

import "testing"

func TestProtocolKeys(t *testing.T) {
	// Expected values from career_protocol::facts::{normalise,match_key,tombstone_key}.
	str := func(s string) *string { return &s }
	for _, tc := range []struct {
		kind, text                             string
		org                                    *string
		title, dates, normal, match, tombstone string
	}{
		{"skill", " ––ŁÓDŹ..東京/٣ ¹!", nil, "", "", "łódź 東京 ٣ ¹", "skills|łódź 東京 ٣ ¹", "skills|łódź 東京 ٣ ¹"},
		{"skill", "İ.T İ", nil, "", "", "i\u0307 t i\u0307", "skills|i\u0307 t i\u0307", "skills|i\u0307 t i\u0307"},
		{"skill", "\u1c89-\U00010d50 \U00016ea0", nil, "", "", "\u1c8a \U00010d70 \U00016ebb", "skills|\u1c8a \U00010d70 \U00016ebb", "skills|\u1c8a \U00010d70 \U00016ebb"},
		{"bullet", "a\u0345!b", str("ignored"), "", "", "a\u0345 b", "experience|a\u0345 b", "experience|a\u0345 b"},
		{"role", "Senior Dev", str("É&CO."), "Dev #2", "2020–23", "senior dev", "experience-role|é co", "experience-role|é co|dev 2|2020 23"},
		{"role", "Ops", nil, "", "", "ops", "experience-role|ops", "experience-role|ops"},
		{"role", "Ops", str(""), "", "", "ops", "experience-role|", "experience-role|||"},
		{"not_true", "///", nil, "", "", "", "told_user|", "told_user|"},
	} {
		if got := Normalise(tc.text); got != tc.normal {
			t.Errorf("Normalise(%q)=%q want %q", tc.text, got, tc.normal)
		}
		if got := MatchKey(tc.kind, tc.text, tc.org); got != tc.match {
			t.Errorf("match %s %q=%q want %q", tc.kind, tc.text, got, tc.match)
		}
		if got := TombstoneKey(tc.kind, tc.text, tc.org, tc.title, tc.dates); got != tc.tombstone {
			t.Errorf("tombstone %s %q=%q want %q", tc.kind, tc.text, got, tc.tombstone)
		}
	}
}
