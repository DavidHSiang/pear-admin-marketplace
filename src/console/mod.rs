mod import;
mod initialize_disables;
mod inspire;
mod recovery;
mod redispatch;
mod role;
mod rollback;

use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("inspire").hourly();
    schedule
        .command("marketplace:redispatch")
        .every_minute()
        .without_overlapping();
}
