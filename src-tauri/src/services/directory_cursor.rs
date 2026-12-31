//! Directory cursor scope and selection policy. A numeric USN has meaning
//! only within the verified controller incarnation and authenticated identity.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DirectoryCursor {
    pub(crate) owner: [u8; 16],
    pub(crate) identity: [u8; 32],
    pub(crate) watermark: i64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DirectoryIdentity {
    pub(crate) digest: [u8; 32],
    pub(crate) watermark: i64,
}

/// Prior is present only for a delta. Next is absent for complete full-only
/// selections where directory/authentication identity could not be established.
#[derive(Clone)]
pub(crate) struct DirectoryCommit {
    pub(crate) prior: Option<DirectoryCursor>,
    pub(crate) next: Option<DirectoryCursor>,
}

impl DirectoryCommit {
    pub(crate) fn plan(
        owner: [u8; 16],
        prior: Option<&DirectoryCursor>,
        before: Option<&DirectoryIdentity>,
        force_full: bool,
    ) -> Self {
        let next = before
            .filter(|identity| identity.watermark >= 0)
            .map(|identity| DirectoryCursor {
                owner,
                identity: identity.digest,
                watermark: identity.watermark,
            });
        let prior = prior
            .filter(|prior| {
                !force_full
                    && next.as_ref().is_some_and(|next| {
                        prior.owner == next.owner
                            && prior.identity == next.identity
                            && prior.watermark >= 0
                            && prior.watermark <= next.watermark
                            && prior.watermark.checked_add(1).is_some()
                    })
            })
            .cloned();
        Self { prior, next }
    }

    pub(crate) fn since(&self) -> Option<i64> {
        self.prior
            .as_ref()
            .and_then(|prior| prior.watermark.checked_add(1))
    }

    pub(crate) fn full(&self) -> bool {
        self.prior.is_none()
    }

    pub(crate) fn verified_after(&self, after: Option<&DirectoryIdentity>) -> bool {
        self.next.as_ref().is_none_or(|before| {
            after.is_some_and(|after| {
                before.identity == after.digest && after.watermark >= before.watermark
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(dc: u8, watermark: i64) -> DirectoryIdentity {
        DirectoryIdentity {
            digest: [dc; 32],
            watermark,
        }
    }

    #[test]
    fn cursor_is_scoped_to_owner_and_controller_incarnation() {
        let owner = [1; 16];
        let first = identity(2, 100);
        let full = DirectoryCommit::plan(owner, None, Some(&first), false);
        assert!(full.full());
        let prior = full.next.as_ref().unwrap();
        let delta = DirectoryCommit::plan(owner, Some(prior), Some(&identity(2, 120)), false);
        assert_eq!(delta.since(), Some(101));
        // Later observations must not advance the pre-query high-water.
        assert!(delta.verified_after(Some(&identity(2, 150))));
        assert_eq!(delta.next.as_ref().unwrap().watermark, 120);
        assert!(!delta.verified_after(Some(&identity(2, 119))));
        assert!(!delta.verified_after(Some(&identity(3, 150))));
        assert!(!delta.verified_after(None));
        // New owner/restart, DC switch (even equal USN), rollback and manual/periodic
        // full all require a replacement snapshot rather than cursor reuse.
        for (next_owner, next_dc, high, force) in [
            ([3; 16], 2, 120, false),
            (owner, 3, 100, false),
            (owner, 2, 99, false),
            (owner, 2, 120, true),
        ] {
            assert!(DirectoryCommit::plan(
                next_owner,
                Some(prior),
                Some(&identity(next_dc, high)),
                force
            )
            .full());
        }
        let unsupported = DirectoryCommit::plan(owner, Some(prior), None, false);
        assert!(unsupported.full() && unsupported.next.is_none());
        let maxed = DirectoryCommit::plan(owner, None, Some(&identity(2, i64::MAX)), false);
        assert!(DirectoryCommit::plan(
            owner,
            maxed.next.as_ref(),
            Some(&identity(2, i64::MAX)),
            false
        )
        .full());
    }
}
