use super::*;
use crate::{
    error::Error,
    google::{self, timetable::Sheet},
};
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Analyze { image: String },
    Preview { sheet: Sheet },
    Calendar { sheet: Sheet, save: bool },
}

pub(super) async fn run(
    request: Request,
    session: &mut conversation::Session,
    config: &Config,
    actions: &Actions<'_>,
    signal: &mut watch::Receiver<u64>,
) -> Value {
    match request {
        Request::Analyze { image } => {
            let decoded =
                tokio::task::spawn_blocking(move || attachments::validate(vec![image])).await;
            if signal.has_changed().unwrap_or(true) {
                return json!({"stage":"error","message":"Analysis cancelled."});
            }
            let images = match decoded {
                Ok(Ok(images)) => images,
                Ok(Err(message)) => return json!({"stage":"error","message":message}),
                Err(_) => return json!({"stage":"error","message":"Local validation failed."}),
            };
            match session.timetable(config, actions, signal, images).await {
                Ok(classes) => json!({"stage":"classes","classes":classes}),
                Err(Error::Turn(message)) => json!({"stage":"error","message":message}),
                Err(Error::Cancelled) => json!({"stage":"error","message":"Analysis cancelled."}),
                Err(_) => {
                    json!({"stage":"error","message":"Check native ChatGPT sign-in, model availability and network in Tools."})
                }
            }
        }
        Request::Preview { sheet } => match sheet.preview() {
            Ok(preview) => json!({"stage":"preview","preview":preview}),
            Err(fault) => json!({"stage":"error","message":fault.1}),
        },
        Request::Calendar { sheet, save } => {
            let calendar = actions.manager.permissions().for_workspace();
            let Some(mut turn) = google::Turn::new(&calendar, None, 16384) else {
                return json!({"stage":"error","message":"Google access is off. Enable Google access at launch."});
            };
            let transition = turn.transition.clone();
            let work = sheet.run(&mut turn, save);
            tokio::pin!(work);
            let result = tokio::select! {
                biased;
                _=signal.changed()=>{
                    if transition.cancel(){work.await}else{
                        return json!({"stage":"error","message":"Calendar request cancelled."});
                    }
                },
                result=&mut work=>result,
            };
            match result {
                Ok(report) => json!({"stage":"report","report":report,"save":save}),
                Err(fault) => json!({"stage":"error","message":match fault.0{
                    "google_auth"|"google_credentials"|"google_write_disabled"=>"Check Google connection and Calendar write permission in Settings.",
                    _=>fault.1
                }}),
            }
        }
    }
}
