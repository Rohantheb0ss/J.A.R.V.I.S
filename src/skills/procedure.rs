//! Reviewed desktop procedures are ordinary, data-only manifests with one private undo copy.
use super::{store::Package, *};

const INTRO: &str = "\nUse fresh observations, find the current targets and request any required permissions. Verify the result before reporting success.\n\n";

fn plain_text(value: &str) -> bool {
    // Keep only prose and optional numbered steps. A task's readings, coordinates,
    // IDs, paths, links and approval codes have no place in reusable instructions.
    if !ordinary_text(value) || !value.chars().any(char::is_alphabetic) {
        return false;
    }
    let lower = value.to_ascii_lowercase().replace('-', " ");
    if [
        "private key",
        "password",
        "api key",
        "secret",
        "token",
        "bearer ",
        "session cookie",
        "approval code",
        "pairing code",
        "recovery code",
        "control id",
        "window id",
        "action id",
        "credential",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return false;
    }
    value.split('\n').all(|line| {
        let line = line.trim_start_matches(' ');
        let prose = match line.split_once(". ") {
            Some((n, rest)) if n.len() <= 2 && n.parse::<u8>().is_ok() => rest,
            _ => line,
        };
        prose
            .chars()
            .all(|ch| ch.is_alphabetic() || " .,'’!?-()".contains(ch))
    })
}

fn validate(data: &Metadata, text: &str) -> Result<()> {
    if !name(&data.name) || data.name.bytes().any(|b| b.is_ascii_digit()) || !plain_text(&data.name)
    {
        return Err(invalid(
            "Use lowercase words joined by hyphens, up to 48 letters and hyphens.",
        ));
    }
    if data.description.len() > 160
        || text.len() > 2048
        || !plain_text(&data.description)
        || !plain_text(text)
    {
        return Err(invalid(
            "Use a sample prompt up to 160 bytes and plain steps up to 2 KiB. Leave out private details, links, codes and numbers except step numbers.",
        ));
    }
    Ok(())
}

fn revision(version: &str) -> Result<u32> {
    version
        .strip_prefix("1.0.")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| invalid("Invalid procedure version."))
}

impl Package {
    pub(super) fn procedure_text(&self) -> Result<&str> {
        if self.paths().count() != 1 {
            return Err(invalid("A local procedure cannot have attached resources."));
        }
        let text = self
            .body
            .strip_prefix(INTRO)
            .and_then(|body| body.strip_suffix('\n'))
            .ok_or_else(|| invalid("Invalid local procedure format."))?;
        validate(&self.data, text)?;
        Ok(text)
    }

    pub(super) fn previous(&self) -> Result<Option<Self>> {
        let history = self
            .history
            .as_ref()
            .ok_or_else(|| invalid("Only local procedures can be edited."))?;
        self.procedure_text()?;
        let version = revision(&self.data.version)?;
        if history.is_empty() && version == 0 {
            return Ok(None);
        }
        let previous = Self::bundled(history, None)?;
        previous.procedure_text()?;
        if previous.data.name != self.data.name
            || revision(&previous.data.version)?.checked_add(1) != Some(version)
        {
            return Err(invalid(
                "This previous version no longer matches the installed procedure.",
            ));
        }
        Ok(Some(previous))
    }

    pub(super) fn draft(
        name: String,
        description: String,
        text: &str,
        current: Option<&Self>,
    ) -> Result<Self> {
        let (patch, history) = if let Some(old) = current {
            let patch = revision(&old.data.version)?
                .checked_add(1)
                .ok_or_else(|| invalid("Cannot increment this procedure version."))?;
            (
                patch,
                old.resource(MANIFEST)
                    .ok_or_else(|| invalid("Missing procedure text."))?,
            )
        } else {
            (0, "")
        };
        let data = Metadata {
            name,
            description,
            version: format!("1.0.{patch}"),
        };
        validate(&data, text)?;
        let header = toml::to_string(&data).map_err(|_| invalid("Cannot format the procedure."))?;
        let mut package = Self::bundled(&format!("+++\n{header}+++\n{INTRO}{text}\n"), None)?;
        package.history = Some(history.to_owned());
        Ok(package)
    }
}
