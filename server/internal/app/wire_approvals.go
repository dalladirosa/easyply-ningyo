package app

import "github.com/dalladirosa/easyply-ningyo/server/internal/approvals"

func wireApprovals(d *Deps) error {
	approvals.Register(d.Router, d.Runner, d.Queue, d.Events, d.Models)
	return nil
}
