use super::*;
use crate::{
    error::Error,
    permissions::{WebGrant, WorkspaceAccess, WorkspaceScope},
};

pub(crate) async fn local_policy(
    permissions: &Permissions,
    input: &str,
    productivity: bool,
) -> crate::error::Result<Value> {
    const USAGE: &str = "Use /workspace-access to review. Set /workspace-access <gmail|calendar|productivity|drafts> <ask|session|today>.";
    let epoch = permissions.google_epoch().ok_or_else(|| {
        Error::Setup("Workspace policies require an interactive --allow-google session.".into())
    })?;
    let vault = Vault::open_google()?;
    let state: State = vault.load_value()?;
    if input.is_empty() {
        let connection = state
            .account()
            .ok()
            .map(|account| account.connection_id.as_str());
        return Ok(permissions.workspace_status(connection));
    }
    let mut words = input.split_ascii_whitespace();
    let (Some(category), Some(mode), None) = (words.next(), words.next(), words.next()) else {
        return Err(Error::Setup(USAGE.into()));
    };
    let scope = WorkspaceScope::parse(category).ok_or_else(|| Error::Setup(USAGE.into()))?;
    if permissions.paired_workspace() && scope != WorkspaceScope::Calendar {
        return Err(crate::google::setup(DENIED));
    }
    let access = match mode {
        "ask" => WorkspaceAccess::Ask,
        "session" => WorkspaceAccess::Session,
        "today" => WorkspaceAccess::Today,
        _ => return Err(Error::Setup(USAGE.into())),
    };
    let account = state.account().map_err(crate::google::setup)?;
    if access != WorkspaceAccess::Ask {
        if scope == WorkspaceScope::Productivity && !productivity {
            return Err(Error::Setup(
                "Local productivity policies require --allow-productivity.".into(),
            ));
        }
        if scope == WorkspaceScope::Drafts
            && (!permissions.google_writes() || !state.writes().gmail)
        {
            return Err(Error::Setup(
                "Draft policies require Gmail write consent and --allow-google-writes.".into(),
            ));
        }
    }
    let expiry = if access == WorkspaceAccess::Today {
        Some(permissions.workspace_midnight().ok_or_else(|| {
            Error::Setup("Workspace daily storage or a fixed local midnight is unavailable.".into())
        })?)
    } else {
        None
    };
    let grant = if access == WorkspaceAccess::Ask {
        None
    } else {
        let until = expiry.map_or_else(
            || "this console session".into(),
            |time| {
                format!(
                    "local midnight ({})",
                    Permissions::workspace_expiry_label(time)
                )
            },
        );
        let summary = format!(
            "Workspace policy for {}\nAllow {} through {until}.\nSelected evidence may be sent to authenticated ChatGPT. This policy applies to foreground typed requests.",
            crate::terminal::safe_text(&account.email),
            scope.description()
        );
        Some(
            permissions
                .approve_google_preview(summary)
                .await
                .map_err(|_| crate::google::setup(DENIED))?,
        )
    };
    let latest: State = vault.load_value()?;
    if latest.account().ok() != Some(account)
        || (scope == WorkspaceScope::Drafts
            && access != WorkspaceAccess::Ask
            && !latest.writes().gmail)
        || !permissions.install_workspace_policy(
            epoch,
            scope,
            &account.connection_id,
            access,
            expiry,
            grant.as_ref(),
        )
    {
        return Err(Error::Setup("Workspace policy could not be applied. Check the account, current permissions and protected daily storage.".into()));
    }
    Ok(permissions.workspace_status(Some(&account.connection_id)))
}

impl Turn<'_> {
    pub(super) async fn authorize_access(
        &self,
        scope: Option<WorkspaceScope>,
        account: &Account,
        notice: String,
        preview: bool,
    ) -> Result<WebGrant<'_>> {
        if !self.recheck() {
            return Err(DENIED);
        }
        if let Some(lease) = scope.and_then(|scope| {
            self.permissions
                .workspace_lease(self.epoch, scope, &account.connection_id)
        }) {
            self.policy_leases.borrow_mut().push(lease.clone());
            return Ok(WebGrant::from_policy(lease));
        }
        if preview {
            self.permissions
                .approve_google_preview(notice)
                .await
                .map_err(|_| DENIED)
        } else {
            self.permissions
                .approve_google(notice)
                .await
                .map_err(|_| DENIED)
        }
    }
}
