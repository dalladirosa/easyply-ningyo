package app

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/mail"
	"github.com/dalladirosa/easyply-ningyo/server/internal/mail/gmail"
	periodicjobs "github.com/dalladirosa/easyply-ningyo/server/internal/periodic"
)

// wireMail builds the mail feature: constructs it from d, mounts its routes on d.Router and
// registers its task handlers on d.Runner.
func wireMail(d *Deps) error {
	s := mail.Service{Events: d.Events, Queue: d.Queue, Models: d.Models, Box: d.Box, Config: d.Config,
		Google: gmail.New(d.Config.GoogleClientID, d.Config.GoogleClientSecret, d.Config.PublicURL)}
	s.Register(d.Router, d.Runner)
	periodicjobs.Register(d.Events, d.Runner)
	return nil
}
