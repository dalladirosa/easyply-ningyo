package app

import "github.com/dalladirosa/easyply-ningyo/server/internal/feedback"

func wireFeedback(d *Deps) error {
	feedback.Register(d.Router, d.Runner, d.Queue, d.Events, d.Models)
	return nil
}
