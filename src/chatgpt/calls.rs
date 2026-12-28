use super::fail;
use crate::error::Result;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

const MAX_ITEMS: usize = 64;
const MAX_ARGUMENTS: usize = 16 * 1024;
pub(crate) const NAMESPACE: &str = "jarvis_local";

#[derive(Debug)]
pub(crate) struct FunctionCall {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) namespace: Option<String>,
    pub(crate) arguments: String,
}

impl FunctionCall {
    fn argument_limit(&self) -> usize {
        #[cfg(feature = "desktop")]
        if crate::conversation::action_name(self) == Some(crate::desktop::diagram::TOOL) {
            // Only the diagram validator can authorize the larger 3D layout.
            return crate::desktop::diagram::MODEL_BYTES;
        }
        MAX_ARGUMENTS
    }
}

#[derive(Default)]
pub(super) struct Calls {
    partial: BTreeMap<u64, Partial>,
}

#[derive(Default)]
struct Partial {
    item_id: String,
    fragment: String,
    arguments: Option<String>,
    announced: Option<FunctionCall>,
}

impl Calls {
    pub fn event(&mut self, kind: &str, event: &Value) -> Result<()> {
        match kind {
            "response.output_item.added" | "response.output_item.done"
                if event["item"]["type"] == "function_call" =>
            {
                let item = &event["item"];
                let pending = self.part(event, &item["id"])?;
                let call = parse_call(item)?;
                if let Some(prior) = &pending.announced
                    && (prior.id != call.id
                        || prior.name != call.name
                        || prior.namespace != call.namespace)
                {
                    return Err(invalid());
                }
                if kind == "response.output_item.added" {
                    if pending.announced.is_some()
                        || !pending.fragment.is_empty()
                        || pending.arguments.is_some()
                    {
                        return Err(invalid());
                    }
                    pending.fragment.clone_from(&call.arguments);
                } else {
                    pending.finish(&call.arguments, call.argument_limit())?;
                }
                pending.announced = Some(call);
            }
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                let pending = self.part(event, &event["item_id"])?;
                // Unidentified fragments retain the ordinary tool budget.
                let limit = pending
                    .announced
                    .as_ref()
                    .map_or(MAX_ARGUMENTS, FunctionCall::argument_limit);
                if kind.ends_with(".delta") {
                    let delta = event["delta"].as_str().ok_or_else(invalid)?;
                    if pending.arguments.is_some() || pending.fragment.len() + delta.len() > limit {
                        return Err(invalid());
                    }
                    pending.fragment.push_str(delta);
                } else {
                    pending.finish(event["arguments"].as_str().ok_or_else(invalid)?, limit)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn part(&mut self, event: &Value, item_id: &Value) -> Result<&mut Partial> {
        let index = event["output_index"]
            .as_u64()
            .filter(|index| *index < MAX_ITEMS as u64)
            .ok_or_else(invalid)?;
        let id = identifier(item_id)?;
        let pending = self.partial.entry(index).or_default();
        if pending.item_id.is_empty() {
            pending.item_id = id.into();
        } else if pending.item_id != id {
            return Err(invalid());
        }
        Ok(pending)
    }

    pub fn completed(&self, response: &Value) -> Result<(Vec<Value>, Vec<FunctionCall>)> {
        let items = response["output"]
            .as_array()
            .filter(|items| items.len() <= MAX_ITEMS)
            .ok_or_else(invalid)?;
        let mut calls = Vec::new();
        let mut call_ids = HashSet::new();
        let mut item_ids = HashSet::new();
        for (index, item) in items.iter().enumerate() {
            let partial = self.partial.get(&(index as u64));
            match item["type"].as_str() {
                Some("function_call") => {
                    let item_id = identifier(&item["id"])?;
                    let call = parse_call(item)?;
                    if item
                        .get("status")
                        .is_some_and(|status| status != "completed")
                        || partial.is_some_and(|part| !part.matches(item_id, &call))
                        || !item_ids.insert(item_id)
                        || !call_ids.insert(call.id.clone())
                    {
                        return Err(invalid());
                    }
                    calls.push(call);
                }
                Some("reasoning" | "message") if partial.is_none() => {}
                _ => return Err(invalid()),
            }
        }
        if self
            .partial
            .keys()
            .any(|index| *index >= items.len() as u64)
        {
            return Err(invalid());
        }
        Ok((items.clone(), calls))
    }
}

impl Partial {
    fn finish(&mut self, arguments: &str, limit: usize) -> Result<()> {
        if arguments.len() > limit
            || !arguments.starts_with(&self.fragment)
            || self
                .arguments
                .as_deref()
                .is_some_and(|prior| prior != arguments)
        {
            return Err(invalid());
        }
        self.arguments = Some(arguments.into());
        Ok(())
    }

    fn matches(&self, item_id: &str, call: &FunctionCall) -> bool {
        self.item_id == item_id
            && call.arguments.starts_with(&self.fragment)
            && self
                .arguments
                .as_deref()
                .is_none_or(|previous| previous == call.arguments)
            && self.announced.as_ref().is_none_or(|previous| {
                previous.id == call.id
                    && previous.name == call.name
                    && previous.namespace == call.namespace
            })
    }
}

fn parse_call(item: &Value) -> Result<FunctionCall> {
    let namespace = match item.get("namespace") {
        None | Some(Value::Null) => None,
        Some(value) => Some(identifier(value)?.into()),
    };
    let mut call = FunctionCall {
        id: identifier(&item["call_id"])?.into(),
        name: identifier(&item["name"])?.into(),
        namespace,
        arguments: String::new(),
    };
    call.arguments = item["arguments"]
        .as_str()
        .filter(|args| args.len() <= call.argument_limit())
        .ok_or_else(invalid)?
        .into();
    Ok(call)
}

fn identifier(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        })
        .ok_or_else(invalid)
}

fn invalid() -> crate::error::Error {
    fail("OpenAI sent inconsistent or oversized Responses function-call data.")
}
