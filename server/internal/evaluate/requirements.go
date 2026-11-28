package evaluate

import (
	"context"
	"encoding/json"
	"strings"
	"unicode/utf8"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
)

type requirements struct {
	Skills     []string `json:"skills"`
	Seniority  *string  `json:"seniority"`
	Salary     *string  `json:"salary"`
	Location   *string  `json:"location"`
	Remote     *bool    `json:"remote"`
	Visa       *bool    `json:"visa"`
	Exclusions []string `json:"exclusions"`
}

func objectIn(reply string) []byte {
	start, end := strings.IndexByte(reply, '{'), strings.LastIndexByte(reply, '}')
	if start < 0 || end <= start {
		return nil
	}
	return []byte(reply[start : end+1])
}
func parseRequirements(body []byte) requirements {
	var req requirements
	if json.Unmarshal(body, &req) != nil || req.Skills == nil {
		return requirements{Skills: []string{}, Exclusions: []string{}}
	}
	if req.Exclusions == nil {
		req.Exclusions = []string{}
	}
	return req
}

// requirements reuses even an empty extraction: only NULL and {} mean not extracted.
func (s *Service) requirements(ctx context.Context, provider ai.Provider, user, job string) (requirements, error) {
	var cached []byte
	var description string
	err := s.db.QueryRow(ctx, `SELECT NULLIF(requirements,'{}'::jsonb),description FROM jobs WHERE id=$1 AND user_id=$2`, job, user).Scan(&cached, &description)
	if err != nil {
		return requirements{}, err
	}
	if len(cached) > 0 {
		return parseRequirements(cached), nil
	}
	req := requirements{Skills: []string{}, Exclusions: []string{}}
	if len(strings.TrimSpace(description)) >= 40 {
		const system = `Read a job posting and return ONLY JSON: {"skills":["rust","postgres"],"seniority":"staff","salary":"$180k-$220k","location":"SF","remote":true,"visa":false,"exclusions":["on-call"]}. Lowercase skills; omit keys you can't tell.`
		end := min(12000, len(description))
		for end < len(description) && !utf8.RuneStart(description[end]) {
			end--
		}
		c, err := provider.Complete(ctx, system, "Job posting:\n"+description[:end])
		if err != nil {
			return req, err
		}
		req = parseRequirements(objectIn(c.Text))
	}
	_, err = s.db.Exec(ctx, `UPDATE jobs SET requirements=$2 WHERE id=$1 AND user_id=$3`, job, req, user)
	return req, err
}
