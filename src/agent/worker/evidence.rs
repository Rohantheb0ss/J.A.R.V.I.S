use super::{Action, folder};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Evidence {
    Number(f64),
    Memory(Memory),
    Cpu(Cpu),
    Storage(Storage),
    Folder { folder_scan: folder::Observation },
    FolderSummary { folder_summary: folder::Summary },
}

impl Evidence {
    pub(super) fn resource_line(&self) -> Option<String> {
        Some(match self {
            Self::Memory(memory) => format!(
                "Memory: {:.1}% used, {} bytes available.",
                memory.used_percent, memory.available_physical_bytes
            ),
            Self::Cpu(cpu) => format!(
                "CPU: {:.1}% over a {} ms sample.",
                cpu.cpu_percent, cpu.sample_ms
            ),
            Self::Storage(storage) => {
                let mut text = String::from("Mounted storage:");
                if storage.drives.is_empty() {
                    text.push_str(" No mounted drives reported.");
                }
                for drive in &storage.drives {
                    use std::fmt::Write as _;
                    if let Some(capacity) = &drive.capacity {
                        let _ = write!(
                            text,
                            " {}: {} bytes available of {}.",
                            drive.drive_letter, capacity.available_bytes, capacity.total_bytes
                        );
                    } else {
                        let _ = write!(text, " {}: capacity unavailable.", drive.drive_letter);
                    }
                }
                text
            }
            _ => return None,
        })
    }

    pub(super) fn from_receipt(action: Action, receipt: Value) -> Option<Self> {
        let evidence = match action {
            Action::Calculate { .. } => Self::Number(receipt["result"].as_f64()?),
            Action::Memory => Self::Memory(serde_json::from_value(receipt).ok()?),
            Action::Cpu => Self::Cpu(serde_json::from_value(receipt).ok()?),
            Action::Storage { .. } => Self::Storage(serde_json::from_value(receipt).ok()?),
            Action::InspectFolder => {
                let folder_scan: folder::Observation = serde_json::from_value(receipt).ok()?;
                folder_scan.largest_files.as_ref()?;
                Self::Folder { folder_scan }
            }
            Action::SummarizeFolder => return None,
        };
        evidence.valid_for(action).then_some(evidence)
    }

    pub(super) fn valid_for(&self, action: Action) -> bool {
        match (self, action) {
            (Self::Number(value), Action::Calculate { .. }) => value.is_finite(),
            (Self::Memory(memory), Action::Memory) => {
                memory.total_physical_bytes > 0
                    && memory
                        .used_physical_bytes
                        .checked_add(memory.available_physical_bytes)
                        == Some(memory.total_physical_bytes)
                    && percentage(memory.used_percent)
            }
            (Self::Cpu(cpu), Action::Cpu) => cpu.sample_ms > 0 && percentage(cpu.cpu_percent),
            (Self::Storage(storage), Action::Storage { drive_letter }) => {
                storage.valid(drive_letter)
            }
            (Self::Folder { folder_scan }, Action::InspectFolder) => folder_scan.valid(),
            (Self::FolderSummary { .. }, Action::SummarizeFolder) => true,
            _ => false,
        }
    }

    pub(super) fn number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Cpu(cpu) => Some(cpu.cpu_percent),
            Self::Memory(memory) => Some(memory.used_percent),
            Self::Storage(_) | Self::Folder { .. } | Self::FolderSummary { .. } => None,
        }
    }

    pub(super) fn checkpoint_copy(&self) -> Self {
        let mut result = self.clone();
        if let Self::Folder { folder_scan } = &mut result {
            folder_scan.largest_files = None;
        }
        result
    }
}

fn percentage(value: f64) -> bool {
    (0.0..=100.0).contains(&value)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Memory {
    total_physical_bytes: u64,
    available_physical_bytes: u64,
    used_physical_bytes: u64,
    used_percent: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Cpu {
    cpu_percent: f64,
    sample_ms: u64,
    counter_scope: CounterScope,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CounterScope {
    System,
    PrimaryProcessorGroup,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Storage {
    drives: Vec<Volume>,
    requested_drive_mounted: Option<bool>,
    pub(super) partial: bool,
}

impl Storage {
    fn valid(&self, requested: Option<char>) -> bool {
        if self.drives.len() > 26
            || self.requested_drive_mounted != requested.map(|_| !self.drives.is_empty())
            || self.partial
                != self
                    .drives
                    .iter()
                    .any(|drive| drive.capacity_status != CapacityStatus::Available)
        {
            return false;
        }
        let mut seen = 0u32;
        for drive in &self.drives {
            let letter = drive.drive_letter;
            if !letter.is_ascii_uppercase()
                || requested.is_some_and(|value| !value.eq_ignore_ascii_case(&letter))
            {
                return false;
            }
            let bit = 1 << (letter as u32 - 'A' as u32);
            if seen & bit != 0
                || (drive.capacity_status == CapacityStatus::Available) != drive.capacity.is_some()
            {
                return false;
            }
            seen |= bit;
        }
        true
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Volume {
    drive_letter: char,
    drive_type: DriveType,
    capacity_status: CapacityStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    capacity: Option<Capacity>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum DriveType {
    Fixed,
    Network,
    Removable,
    Optical,
    RamDisk,
    Unavailable,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CapacityStatus {
    Available,
    Unavailable,
    NotQueried,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Capacity {
    total_bytes: u64,
    available_bytes: u64,
    volume_free_bytes: u64,
    used_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn storage_evidence_preserves_capacity_and_rejects_a_different_drive() {
        let receipt = json!({
            "drives": [{
                "drive_letter": "D", "drive_type": "fixed", "capacity_status": "available",
                "capacity": {"total_bytes": 100, "available_bytes": 25, "volume_free_bytes": 30, "used_bytes": 70},
                "device": {"model": "not retained"}
            }],
            "requested_drive_mounted": true,
            "partial": false,
        });
        let observed = Evidence::from_receipt(
            Action::Storage {
                drive_letter: Some('d'),
            },
            receipt.clone(),
        )
        .unwrap();
        let row = &serde_json::to_value(observed).unwrap()["drives"][0];
        assert_eq!(row["capacity"]["available_bytes"], 25);
        assert!(row.get("device").is_none());
        assert!(
            Evidence::from_receipt(
                Action::Storage {
                    drive_letter: Some('C')
                },
                receipt
            )
            .is_none()
        );
    }
}
