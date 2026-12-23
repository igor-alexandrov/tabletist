//! A proposal's life: which step may follow which. A finished proposal
//! takes no step at all, so nothing brings one back; only a pending one
//! can be approved, and only an executing one admitted to commit.

use tabletist_access::proposals::Status;

/// What can happen to a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The person approved the change they were shown.
    Approve,
    /// The person rejected it.
    Reject,
    /// Its time ran out.
    Expire,
    /// Its grant changed or was withdrawn.
    Revoke,
    /// Its write was admitted to commit: `COMMIT` goes next.
    AdmitCommit,
    /// Rolled back: the rows, the table or the target were not those
    /// reviewed.
    Stale,
    /// Nothing written: the database refused, a lock or the time ran out,
    /// no session was had, or it was cancelled; rolled back where a
    /// transaction had begun. Also a `COMMIT` the database answered with a
    /// refusal, which leaves nothing written.
    Fail,
    /// `COMMIT` answered.
    Commit,
    /// Admitted to `COMMIT`, and no answer came: it may have been written.
    LoseAnswer,
}

impl Step {
    pub const ALL: [Self; 9] = [
        Self::Approve,
        Self::Reject,
        Self::Expire,
        Self::Revoke,
        Self::AdmitCommit,
        Self::Stale,
        Self::Fail,
        Self::Commit,
        Self::LoseAnswer,
    ];
}

/// Why a step was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotNow {
    pub status: Status,
    pub step: Step,
}

/// Where `step` takes a proposal that is `status`, or why it cannot.
pub fn step(status: Status, step: Step) -> Result<Status, NotNow> {
    let next = match (status, step) {
        (Status::Pending, Step::Approve) => Some(Status::Executing),
        (Status::Pending, Step::Reject) => Some(Status::Rejected),
        (Status::Pending | Status::Executing, Step::Expire) => Some(Status::Expired),
        (Status::Pending | Status::Executing, Step::Revoke) => Some(Status::Revoked),
        (Status::Executing, Step::AdmitCommit) => Some(Status::Committing),
        (Status::Executing, Step::Stale) => Some(Status::Stale),
        (Status::Executing | Status::Committing, Step::Fail) => Some(Status::Failed),
        (Status::Committing, Step::Commit) => Some(Status::Committed),
        (Status::Committing, Step::LoseAnswer) => Some(Status::Uncertain),
        // Every other pair. An unfinished status names each step it
        // refuses, so a new step is decided for it; a finished one takes
        // none, whatever the step.
        (
            Status::Pending,
            Step::AdmitCommit | Step::Stale | Step::Fail | Step::Commit | Step::LoseAnswer,
        )
        | (Status::Executing, Step::Approve | Step::Reject | Step::Commit | Step::LoseAnswer)
        | (
            Status::Committing,
            Step::Approve
            | Step::Reject
            | Step::Expire
            | Step::Revoke
            | Step::AdmitCommit
            | Step::Stale,
        )
        | (
            Status::Committed
            | Status::Rejected
            | Status::Expired
            | Status::Revoked
            | Status::Stale
            | Status::Failed
            | Status::Uncertain,
            _,
        ) => None,
    };
    next.ok_or(NotNow { status, step })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pair, against the table the spec draws (§8).
    #[test]
    fn each_status_takes_only_the_steps_its_life_has() {
        let allowed = [
            (Status::Pending, Step::Approve, Status::Executing),
            (Status::Pending, Step::Reject, Status::Rejected),
            (Status::Pending, Step::Expire, Status::Expired),
            (Status::Pending, Step::Revoke, Status::Revoked),
            (Status::Executing, Step::Expire, Status::Expired),
            (Status::Executing, Step::Revoke, Status::Revoked),
            (Status::Executing, Step::AdmitCommit, Status::Committing),
            (Status::Executing, Step::Stale, Status::Stale),
            (Status::Executing, Step::Fail, Status::Failed),
            (Status::Committing, Step::Fail, Status::Failed),
            (Status::Committing, Step::Commit, Status::Committed),
            (Status::Committing, Step::LoseAnswer, Status::Uncertain),
        ];
        for status in Status::ALL {
            for taken in Step::ALL {
                let expected = allowed
                    .iter()
                    .find(|(from, by, _)| *from == status && *by == taken)
                    .map(|(_, _, to)| *to);
                assert_eq!(
                    step(status, taken).ok(),
                    expected,
                    "{status:?} by {taken:?}"
                );
            }
        }
    }

    #[test]
    fn nothing_brings_a_finished_proposal_back() {
        for status in Status::ALL.into_iter().filter(|status| status.finished()) {
            for taken in Step::ALL {
                assert!(step(status, taken).is_err(), "{status:?} by {taken:?}");
            }
        }
    }

    #[test]
    fn once_admitted_to_commit_nothing_but_the_answer_ends_it() {
        for taken in [Step::Revoke, Step::Expire, Step::Reject, Step::Approve] {
            assert!(step(Status::Committing, taken).is_err(), "{taken:?}");
        }
    }
}
