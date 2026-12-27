//! The typed conversation proposes an ordered list. Rust owns execution and evidence.
use super::{Action, Plan, Step, Tool, checkpoint, folder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const TOOL: &str = "propose_read_only_workflow";
const MAX_OPERATIONS: usize = 4;
const MAX_ARGUMENT_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) enum Inspection {
    #[serde(rename = "get_memory_usage")]
    Memory,
    #[serde(rename = "get_cpu_usage")]
    Cpu,
    #[serde(rename = "get_storage_usage")]
    Storage,
    #[serde(rename = "analyze_storage")]
    Folder,
}

impl Inspection {
    fn step(self) -> Step {
        let (description, action) = match self {
            Self::Memory => ("Read physical memory usage", Action::Memory),
            Self::Cpu => ("Sample processor usage", Action::Cpu),
            Self::Storage => (
                "Read mounted drive capacity",
                Action::Storage { drive_letter: None },
            ),
            Self::Folder => (
                "Inventory authorized filesystem metadata",
                Action::InspectFolder,
            ),
        };
        Step {
            description,
            action,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    operations: Vec<Inspection>,
    folder: Option<String>,
}

pub(crate) fn definition(details: bool, metadata: bool) -> Value {
    let mut operations = vec![Tool::MemoryUsage.name(), Tool::CpuUsage.name()];
    if details {
        operations.push(Tool::StorageUsage.name());
    }
    let folder = details && metadata;
    if folder {
        operations.push(Tool::AnalyzeStorage.name());
    }
    let sequence = if folder {
        "One to four distinct checks in request order. You may combine system checks with one analyze_storage. Rust adds the folder summary."
    } else {
        "Choose distinct system checks in request order."
    };
    let path = if folder {
        "For analyze_storage only, copy the exact absolute folder path from the current user message. Ask the user to quote paths containing spaces. Otherwise null."
    } else {
        "Use null."
    };
    json!({
        "type":"function",
        "name":TOOL,
        "strict":true,
        "description":"Propose only requested read-only checks. Rust validates, queues and reports verified results.",
        "parameters":{
            "type":"object","additionalProperties":false,"required":["operations","folder"],
            "properties":{
                "operations":{"type":"array","items":{"type":"string","enum":operations},
                    "description":sequence},
                "folder":{"type":["string","null"],
                    "description":path}
            }
        }
    })
}

// Both fresh and recovered proposals expand through this allowlist. The model
// cannot supply a summary step, select its input, or request a second folder.
pub(super) fn ordered(operations: &[Inspection]) -> Option<Plan> {
    if operations.len() > MAX_OPERATIONS
        || operations
            .iter()
            .enumerate()
            .any(|(index, op)| operations[..index].contains(op))
    {
        return None;
    }
    let objective = match operations {
        [Inspection::Folder] => "Inspect and summarize an approved folder.",
        ops if ops.contains(&Inspection::Folder) => {
            "Inspect the requested system resources and summarize an approved folder."
        }
        _ => "Inspect the requested system resources and summarize the readings.",
    };
    let mut steps = Vec::new();
    for &operation in operations {
        steps.push(operation.step());
        if operation == Inspection::Folder {
            steps.push(Step {
                description: "Summarize the verified folder evidence",
                action: Action::SummarizeFolder,
            });
        }
    }
    Plan::new(objective, steps)
}

pub(crate) fn validate(
    arguments: &str,
    message: &str,
    details: bool,
    metadata: bool,
) -> Result<Plan, &'static str> {
    if arguments.len() > MAX_ARGUMENT_BYTES {
        return Err("The workflow proposal exceeded its argument limit.");
    }
    let draft: Proposal = serde_json::from_str(arguments)
        .map_err(|_| "The proposal has malformed arguments or an unsupported operation.")?;
    let mut plan = ordered(&draft.operations)
        .ok_or("Choose distinct system checks, one folder inventory, or both.")?;
    if draft.operations.contains(&Inspection::Folder) {
        if !details || !metadata {
            return Err(
                "Folder inspection needs --allow-system-details and local metadata approval.",
            );
        }
        let path = draft
            .folder
            .as_deref()
            .filter(|path| mentioned(message, path))
            .ok_or(
                "Specify the exact local folder in this message. Quote paths containing spaces.",
            )?;
        plan.folder_path = Some(folder::path(path)?);
    } else if draft.folder.is_some() {
        return Err("A folder path can only be used with a folder inventory.");
    }
    if draft.operations.contains(&Inspection::Storage) && !details {
        return Err("Mounted drive capacity requires --allow-system-details.");
    }
    Ok(plan)
}

fn mentioned(message: &str, path: &str) -> bool {
    if path.is_empty() || path.trim() != path || path.contains('"') {
        return false;
    }
    message.match_indices(path).any(|(offset, _)| {
        let before = message[..offset].chars().next_back();
        let after = &message[offset + path.len()..];
        if let Some(quote @ ('\'' | '"')) = before {
            return after.starts_with(quote);
        }
        !path.chars().any(char::is_whitespace)
            && before.is_none_or(|c| c.is_whitespace() || c == '(')
            && (after.chars().next().is_none_or(char::is_whitespace)
                || after
                    .strip_prefix(['.', ',', ')', '?', '!'])
                    .is_some_and(|rest| rest.chars().next().is_none_or(char::is_whitespace)))
    })
}

pub(crate) fn checkpoint(plan: Plan, pause: bool) -> Result<Plan, &'static str> {
    let mut operations = Vec::new();
    for step in plan.steps {
        operations.push(match step.action {
            Action::Memory => Inspection::Memory,
            Action::Cpu => Inspection::Cpu,
            Action::Storage { drive_letter: None } => Inspection::Storage,
            Action::InspectFolder => Inspection::Folder,
            Action::SummarizeFolder => continue,
            _ => return Err("Only supported inspections can be checkpointed here."),
        });
    }
    checkpoint::start_planned(operations, plan.folder_path, pause)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planner_validates_registered_operations_shape_and_budget() {
        for (inspection, tool) in [
            (Inspection::Memory, Tool::MemoryUsage),
            (Inspection::Cpu, Tool::CpuUsage),
            (Inspection::Storage, Tool::StorageUsage),
            (Inspection::Folder, Tool::AnalyzeStorage),
        ] {
            assert_eq!(serde_json::to_value(inspection).unwrap(), tool.name());
        }
        assert!(
            validate(
                r#"{"operations":["get_cpu_usage"],"folder":null}"#,
                "Read the CPU.",
                false,
                false
            )
            .is_ok()
        );
        for raw in [
            "{",
            r#"{"operations":[],"folder":null}"#,
            r#"{"operations":["get_cpu_usage","get_memory_usage","get_storage_usage","get_cpu_usage"],"folder":null}"#,
            r#"{"operations":["get_cpu_usage","get_cpu_usage"],"folder":null}"#,
            r#"{"operations":["get_cpu_usage"],"folder":null,"depends_on":[1]}"#,
            r#"{"operations":[{"tool":"get_cpu_usage","arguments":{"shell":"cmd"}}],"folder":null}"#,
            r#"{"operations":["analyze_storage","get_memory_usage","analyze_storage"],"folder":"C:\\owned"}"#,
            r#"{"operations":["get_cpu_usage","analyze_storage"],"folder":null}"#,
            r#"{"operations":["get_cpu_usage","summarize_folder"],"folder":"C:\\owned"}"#,
            r#"{"operations":["get_cpu_usage"],"folder":"C:\\owned"}"#,
            r#"{"operations":["get_cpu_usage"],"folder":null,"grant":"approved"}"#,
            r#"{"operations":["get_cpu_usage"],"operations":["get_memory_usage"],"folder":null}"#,
        ] {
            assert!(
                validate(raw, r"Inspect C:\owned", true, true).is_err(),
                "{raw}"
            );
        }
        assert!(validate(&" ".repeat(MAX_ARGUMENT_BYTES + 1), "Look?", true, true).is_err());
        assert!(
            validate(
                r#"{"operations":["get_storage_usage"],"folder":null}"#,
                "Check storage.",
                false,
                true
            )
            .is_err()
        );
    }

    #[test]
    fn mixed_proposals_preserve_order_and_bind_one_exact_folder() {
        let raw = json!({
            "operations":["get_cpu_usage","analyze_storage","get_memory_usage","get_storage_usage"],
            "folder":r"C:\Owned files"
        })
        .to_string();
        let message = r#"Check CPU, inventory "C:\Owned files", then memory and storage."#;
        let plan = validate(&raw, message, true, true).unwrap();
        let tools = |plan: &Plan| {
            plan.report()
                .steps
                .iter()
                .map(|step| step.tool)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tools(&plan),
            [
                "get_cpu_usage",
                "analyze_storage",
                "summarize_folder",
                "get_memory_usage",
                "get_storage_usage"
            ]
        );
        let saved = checkpoint(plan.clone(), true).unwrap();
        assert_eq!(tools(&saved), tools(&plan));
        assert_eq!(saved.folder_path, plan.folder_path);
        for (details, metadata) in [(false, false), (false, true), (true, false)] {
            assert!(validate(&raw, message, details, metadata).is_err());
        }
        for request in [
            r#"Check "C:\Owned files\child"."#,
            r"Check C:\Owned files.",
            "Check the previous folder.",
        ] {
            assert!(validate(&raw, request, true, true).is_err());
        }
    }

    #[test]
    fn planner_folder_is_bound_to_the_current_explicit_path() {
        let raw = |path: &str| json!({"operations":["analyze_storage"],"folder":path}).to_string();
        assert!(validate(&raw(r"C:\owned"), r"Summarize C:\owned.", true, true).is_ok());
        assert!(
            validate(
                &raw(r"C:\My Folder"),
                r#"Summarize "C:\My Folder"."#,
                true,
                true
            )
            .is_ok()
        );
        for (path, request) in [
            (r"C:\owned", r"Summarize C:\owned\child."),
            (r"C:\owned", r"Summarize C:\owned.txt"),
            (r"C:\owned", "Summarize the previous folder."),
            (r"C:\My Folder", r"Summarize C:\My Folder"),
            (r"C:\owned\..\other", r"Summarize C:\owned\..\other"),
            (r"C:\Users\.ssh", r"Summarize C:\Users\.ssh"),
            (r"C:\", "Summarize C:\\"),
        ] {
            assert!(
                validate(&raw(path), request, true, true).is_err(),
                "{request}"
            );
        }
        assert!(validate(&raw(r"C:\owned"), r"Inspect C:\owned", true, false).is_err());
    }
}
