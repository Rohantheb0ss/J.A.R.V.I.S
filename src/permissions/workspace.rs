use super::*;

const PURPOSE: &[u8] = b"JARVIS Workspace daily authorization v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkspaceScope {
    Gmail,
    Calendar,
    Productivity,
    Drafts,
}

impl WorkspaceScope {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "gmail" => Some(Self::Gmail),
            "calendar" => Some(Self::Calendar),
            "productivity" => Some(Self::Productivity),
            "drafts" => Some(Self::Drafts),
            _ => None,
        }
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Gmail => "Gmail reads, including draft and reply preparation",
            Self::Calendar => "Calendar reads, including mutation preparation",
            Self::Productivity => "local goals and reminder overview reads",
            Self::Drafts => "Gmail draft saves and edits without delivery or deletion",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspaceAccess {
    Ask,
    Session,
    Today,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    scope: WorkspaceScope,
    connection: String,
    approved: u64,
    expires: u64,
}

impl Record {
    fn valid(&self, now: u64) -> bool {
        self.connection.len() == 32
            && self
                .connection
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            && self.approved > 0
            && self.approved <= now
            && self.expires > self.approved
            && daily::midnight(now) == Some(self.expires)
    }
}

struct Policy {
    scope: WorkspaceScope,
    connection: String,
    lease: Lease,
    record: Option<Record>,
}

#[derive(Default)]
pub(super) struct Policies {
    entries: Vec<Policy>,
    store: Option<daily::Store>,
    storage_error: bool,
}

impl Policies {
    fn open(&mut self, root: &std::path::Path, now: u64) -> bool {
        if self.store.is_some() {
            return true;
        }
        let Ok((store, records)) = daily::Store::open_records(
            root,
            now,
            ("workspace.dpapi", "workspace.lock"),
            PURPOSE,
            4,
            Record::valid,
        ) else {
            self.storage_error = true;
            return false;
        };
        self.store = Some(store);
        self.storage_error = false;
        self.entries
            .extend(records.into_iter().map(|record| Policy {
                scope: record.scope,
                connection: record.connection.clone(),
                lease: daily_lease(now, record.expires),
                record: Some(record),
            }));
        true
    }

    fn persist(&mut self, now: u64) -> bool {
        let Some(store) = &mut self.store else {
            return false;
        };
        let records: Vec<_> = self
            .entries
            .iter()
            .filter_map(|p| p.record.as_ref())
            .filter(|record| record.valid(now))
            .collect();
        if store.save(&records, now).is_ok() {
            return true;
        }
        self.storage_error = true;
        let _ = store.clear_snapshot();
        self.store = None;
        self.entries.retain(|policy| {
            if policy.record.is_some() {
                policy.lease.revoke();
                false
            } else {
                true
            }
        });
        false
    }

    pub(super) fn revoke_all(&mut self) -> usize {
        let entries = std::mem::take(&mut self.entries);
        let persistent = entries.iter().any(|entry| entry.record.is_some());
        for policy in &entries {
            policy.lease.revoke();
        }
        if persistent {
            self.persist(unix_seconds());
        }
        entries.len()
    }

    pub(super) fn close(&mut self) {
        for policy in self.entries.drain(..) {
            policy.lease.revoke();
        }
        self.store = None;
    }

    fn replace(
        &mut self,
        scope: WorkspaceScope,
        connection: &str,
        access: WorkspaceAccess,
        expiry: Option<u64>,
        now: u64,
    ) -> bool {
        let record = match access {
            WorkspaceAccess::Today => {
                let Some(expires) = expiry else { return false };
                let record = Record {
                    scope,
                    connection: connection.into(),
                    approved: now,
                    expires,
                };
                if self.store.is_none() || !record.valid(now) {
                    return false;
                }
                Some(record)
            }
            _ => None,
        };
        let mut persist = record.is_some();
        self.entries.retain(|policy| {
            if policy.scope != scope {
                return true;
            }
            policy.lease.revoke();
            persist |= policy.record.is_some();
            false
        });
        if access != WorkspaceAccess::Ask {
            let lease = record.as_ref().map_or_else(
                || Lease {
                    revoked: Arc::default(),
                    expires: None,
                    daily: None,
                },
                |record| daily_lease(now, record.expires),
            );
            self.entries.push(Policy {
                scope,
                connection: connection.into(),
                lease,
                record,
            });
        }
        if persist && !self.persist(now) {
            self.entries.retain(|policy| {
                if policy.scope != scope {
                    return true;
                }
                policy.lease.revoke();
                false
            });
            return false;
        }
        true
    }

    fn lease(&self, scope: WorkspaceScope, connection: &str) -> Option<Lease> {
        self.entries
            .iter()
            .find(|p| p.scope == scope && p.connection == connection && p.lease.loss().is_none())
            .map(|p| p.lease.clone())
    }
}

impl Permissions {
    pub(crate) fn enable_workspace_daily(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        !state.closed
            && daily::Store::root().is_some_and(|root| state.workspace.open(&root, unix_seconds()))
    }

    pub(crate) fn workspace_midnight(&self) -> Option<u64> {
        self.state.lock().unwrap().workspace.store.as_ref()?;
        daily::midnight(unix_seconds())
    }

    pub(crate) fn workspace_expiry_label(expiry: u64) -> String {
        daily::timestamp(expiry)
    }

    pub(crate) fn install_workspace_policy(
        &self,
        epoch: u64,
        scope: WorkspaceScope,
        connection: &str,
        access: WorkspaceAccess,
        expiry: Option<u64>,
        grant: Option<&WebGrant<'_>>,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        if !self.google_available(&state)
            || self.paired_workspace()
                && !matches!(scope, WorkspaceScope::Calendar | WorkspaceScope::Gmail)
            || state.google_epoch != epoch
            || !state.owns(&TaskId::local_access())
            || (scope == WorkspaceScope::Drafts && !state.google_writes)
            || (access != WorkspaceAccess::Ask
                && !grant.is_some_and(|grant| {
                    grant.lease.loss().is_none()
                        && grant._approval.as_ref().is_some_and(|approval| {
                            Arc::ptr_eq(&self.state, &approval.manager.state)
                                && state.pending.as_ref().is_some_and(|pending| {
                                    pending.google && pending.code == approval.ticket.code
                                })
                        })
                }))
        {
            return false;
        }
        let changed = state
            .workspace
            .replace(scope, connection, access, expiry, unix_seconds());
        if access == WorkspaceAccess::Ask {
            state.google_epoch = state.google_epoch.wrapping_add(1);
        }
        changed
    }

    pub(crate) fn workspace_lease(
        &self,
        epoch: u64,
        scope: WorkspaceScope,
        connection: &str,
    ) -> Option<Lease> {
        let state = self.state.lock().unwrap();
        if !self.google_available(&state)
            || self.paired_workspace()
                && !matches!(scope, WorkspaceScope::Calendar | WorkspaceScope::Gmail)
            || state.google_epoch != epoch
            || !state.owns(&TaskId::local_access())
            || state.pending.is_some()
            || (scope == WorkspaceScope::Drafts && !state.google_writes)
        {
            return None;
        }
        state.workspace.lease(scope, connection)
    }

    pub(crate) fn workspace_status(&self, connection: Option<&str>) -> Value {
        let state = self.state.lock().unwrap();
        let policies: Vec<_> = state
            .workspace
            .entries
            .iter()
            .filter(|p| Some(p.connection.as_str()) == connection && p.lease.loss().is_none())
            .map(|p| {
                json!({"scope":p.scope,"policy":if p.record.is_some() {"today"} else {"session"},
            "expires_at":p.record.as_ref().map(|record| daily::timestamp(record.expires)),
            "enabled": p.scope != WorkspaceScope::Drafts || state.google_writes})
            })
            .collect();
        json!({"default":"ask","policies":policies,"daily_available":state.workspace.store.is_some(),
            "daily_storage_error":state.workspace.storage_error})
    }

    pub(crate) fn workspace_storage_error(&self) -> bool {
        self.state.lock().unwrap().workspace.storage_error
    }

    pub(crate) fn workspace_has_policy(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.google
            && state.owns(&TaskId::local_access())
            && state
                .workspace
                .entries
                .iter()
                .any(|policy| policy.lease.loss().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: &str = "FixtureConnectionAAAAAAAAAAAAAAA";

    #[test]
    fn workspace_policies_bind_account_scope_and_lifetime() {
        let mut policies = Policies::default();
        let now = unix_seconds();
        assert!(policies.replace(
            WorkspaceScope::Gmail,
            ACCOUNT,
            WorkspaceAccess::Session,
            None,
            now
        ));
        let lease = policies.lease(WorkspaceScope::Gmail, ACCOUNT).unwrap();
        assert!(
            policies
                .lease(WorkspaceScope::Gmail, "other-account")
                .is_none()
        );
        assert!(policies.lease(WorkspaceScope::Calendar, ACCOUNT).is_none());
        policies.close();
        assert_eq!(lease.loss(), Some("revoked"));
        assert!(policies.lease(WorkspaceScope::Gmail, ACCOUNT).is_none());
    }

    #[test]
    fn workspace_daily_policy_expires_and_revocation_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("workspace");
        let now = unix_seconds();
        let midnight = daily::midnight(now).unwrap();
        let mut policies = Policies::default();
        assert!(policies.open(&folder, now));
        assert!(policies.replace(
            WorkspaceScope::Calendar,
            ACCOUNT,
            WorkspaceAccess::Today,
            Some(midnight),
            now
        ));
        let record = policies.entries[0].record.as_ref().unwrap();
        assert!(record.valid(now));
        assert!(!record.valid(midnight));
        assert_eq!(daily_lease(midnight, midnight).loss(), Some("expired"));
        policies.close();

        let mut reopened = Policies::default();
        assert!(reopened.open(&folder, now));
        assert_eq!(reopened.entries.len(), 1);
        assert_eq!(reopened.entries[0].scope, WorkspaceScope::Calendar);
        assert_eq!(reopened.revoke_all(), 1);
        reopened.close();
        assert!(policies.open(&folder, now));
        assert!(policies.entries.is_empty());
    }
}
