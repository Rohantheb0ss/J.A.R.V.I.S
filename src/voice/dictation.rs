use super::{
    Control, Event, GeminiKey, Input, Microphone, RECORD_LIMIT, desktop_credentials, gemini,
};
use crate::error::{Error, Result};
use std::time::Duration;
use tokio::{
    sync::mpsc,
    time::{Instant, MissedTickBehavior, interval, sleep_until},
};

enum Capture {
    Start,
    Poll,
    Finish,
}

/// One microphone turn, no speakers, tools, resumption or automatic submission.
pub(crate) async fn dictate(
    commands: &mut mpsc::Receiver<Control>,
    session_key: Option<&GeminiKey>,
    state: impl Fn(&'static str, Option<f32>),
    partial: impl FnMut(&str),
) -> Result<String> {
    let mut stored = None;
    let (key, model) = desktop_credentials(session_key, &mut stored)?;
    let (input, frames) = mpsc::channel(32);
    let (events, mut updates) = mpsc::channel(16);
    let mut mic: Option<Microphone> = None;
    let mut next_level = Instant::now();
    let capture = |operation| {
        let send = |chunk| queue(&input, Input::Audio(chunk));
        match operation {
            Capture::Start => {
                let mut source = Microphone::open()?;
                source.start()?;
                mic = Some(source);
            }
            Capture::Poll => {
                let source = mic.as_mut().ok_or(Error::Cancelled)?;
                for _ in 0..12 {
                    let Some(chunk) = source.next_chunk()? else {
                        break;
                    };
                    if !chunk.is_empty() {
                        let now = Instant::now();
                        if now >= next_level {
                            state("listening", Some(super::audio::level(&chunk)));
                            next_level = now + Duration::from_millis(80);
                        }
                        send(chunk)?;
                    }
                }
            }
            Capture::Finish => {
                for chunk in mic.take().ok_or(Error::Cancelled)?.finish()? {
                    send(chunk)?;
                }
            }
        }
        Ok(())
    };
    state("connecting", None);
    tokio::select! {
        biased;
        result=record(commands,&mut updates,&input,|s|state(s,None),partial,capture)=>result,
        result=gemini::exchange(key,gemini::dictation_setup(&model),frames,&events)=>{
            result.map_err(|e| e.error)?;
            Err(Error::Turn("Gemini Live disconnected during dictation."))
        }
    }
}

fn queue(input: &mpsc::Sender<Input>, frame: Input) -> Result<()> {
    input
        .try_send(frame)
        .map_err(|_| Error::Turn("Gemini Live could not keep up with dictation. Try again."))
}

async fn record(
    commands: &mut mpsc::Receiver<Control>,
    events: &mut mpsc::Receiver<Event>,
    input: &mpsc::Sender<Input>,
    mut state: impl FnMut(&'static str),
    mut partial: impl FnMut(&str),
    mut capture: impl FnMut(Capture) -> Result<()>,
) -> Result<String> {
    tokio::select! {
        biased;
        _=commands.recv()=>return Err(Error::Cancelled),
        event=events.recv()=>if !matches!(event,Some(Event::Ready)){return Err(Error::Turn("Gemini Live did not connect."));},
    }
    if commands.is_closed() {
        return Err(Error::Cancelled);
    }
    capture(Capture::Start)?;
    if commands.is_closed() {
        return Err(Error::Cancelled);
    }
    queue(input, Input::Start)?;
    state("listening");
    let mut polling = interval(Duration::from_millis(20));
    polling.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut deadline = Instant::now() + RECORD_LIMIT;
    let mut recording = true;
    let mut done = false;
    let mut draft = String::new();
    loop {
        tokio::select! {
            biased;
            command=commands.recv()=>{
                if commands.is_closed() || !recording || !matches!(command,Some(Control::Talk)) {return Err(Error::Cancelled);}
                capture(Capture::Finish)?;
                recording=false;
                queue(input,Input::End)?;
                state("processing");
                deadline=Instant::now()+Duration::from_secs(12);
            }
            _=sleep_until(deadline)=>{
                if done && !draft.trim().is_empty() {return Ok(draft.trim().to_owned());}
                return Err(Error::Turn(if recording {"Dictation stopped after 30 seconds. Try a shorter request."} else {"No usable transcript. Check your microphone and try again."}));
            }
            _=polling.tick(),if recording=>capture(Capture::Poll)?,
            event=events.recv()=>{
                let Some(Event::Update(update))=event else {return Err(Error::Turn("Dictation was disconnected."));};
                if update.interrupted || update.go_away || !update.tool_calls.is_empty() || (recording && update.turn_done) {
                    return Err(Error::Turn("Dictation was interrupted. Try again."));
                }
                if let Some(text)=update.input_text {
                    if draft.len()+text.len()>4096 {return Err(Error::Turn("Dictated request is too long."));}
                    draft.push_str(&text);
                    partial(&draft);
                }
                // Input transcripts are unordered relative to model turn completion.
                // Give trailing text a bounded grace period. Only the user can send the draft.
                done|=update.turn_done;
                if done && !draft.is_empty() {
                    deadline=deadline.min(Instant::now()+Duration::from_millis(500));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Update;
    use super::*;
    use serde_json::json;

    fn update(value: serde_json::Value) -> Event {
        Event::Update(Update::parse(&json!({"serverContent":value})).unwrap())
    }

    #[test]
    fn dictation_has_no_tools_restart_handle_or_automatic_microphone() {
        let packet = gemini::dictation_setup("fixture");
        let setup = &packet["setup"];
        assert_eq!(setup["model"], "models/fixture");
        assert!(setup["tools"].is_null() && setup["sessionResumption"].is_null());
        assert_eq!(
            setup["realtimeInputConfig"]["automaticActivityDetection"]["disabled"],
            true
        );
        assert!(setup["inputAudioTranscription"].is_object());
    }

    #[tokio::test]
    async fn cancellation_before_or_during_capture_drops_the_draft() {
        let (command, mut commands) = mpsc::channel(2);
        let (event, mut events) = mpsc::channel(2);
        let (input, mut frames) = mpsc::channel(4);
        command.try_send(Control::Stop).unwrap();
        assert!(matches!(
            record(
                &mut commands,
                &mut events,
                &input,
                |_| {},
                |_| panic!("unexpected text"),
                |_| panic!("unexpected mic")
            )
            .await,
            Err(Error::Cancelled)
        ));
        assert!(frames.try_recv().is_err());
        event.try_send(Event::Ready).unwrap();
        event
            .try_send(update(json!({"inputTranscription":{"text":"do it"}})))
            .unwrap();
        let (provisional, mut preview) = mpsc::unbounded_channel();
        let run = record(
            &mut commands,
            &mut events,
            &input,
            |_| {},
            |text| provisional.send(text.to_owned()).unwrap(),
            |_| Ok(()),
        );
        let cancel = async {
            assert!(matches!(frames.recv().await, Some(Input::Start)));
            assert_eq!(preview.recv().await.as_deref(), Some("do it"));
            command.send(Control::Interrupt).await.unwrap();
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(run, cancel) })
                .await
                .unwrap();
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(frames.try_recv().is_err());
    }

    #[tokio::test]
    async fn revocation_while_opening_the_microphone_cannot_send_audio() {
        let (command, mut commands) = mpsc::channel(1);
        let mut owner = Some(command);
        let (event, mut events) = mpsc::channel(1);
        let (input, mut frames) = mpsc::channel(1);
        event.try_send(Event::Ready).unwrap();
        let result = record(
            &mut commands,
            &mut events,
            &input,
            |_| panic!("unexpected listening state"),
            |_| panic!("unexpected text"),
            |operation| {
                assert!(matches!(operation, Capture::Start));
                drop(owner.take());
                Ok(())
            },
        )
        .await;
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(frames.try_recv().is_err());
    }

    #[tokio::test]
    async fn explicit_finish_uses_only_input_text_including_late_chunks() {
        let (command, mut commands) = mpsc::channel(1);
        let (event, mut events) = mpsc::channel(6);
        let (input, mut frames) = mpsc::channel(4);
        let mut states = Vec::new();
        let mut previews = Vec::new();
        let run = record(
            &mut commands,
            &mut events,
            &input,
            |s| states.push(s),
            |text| previews.push(text.to_owned()),
            |_| Ok(()),
        );
        let reply = async {
            event.send(Event::Ready).await.unwrap();
            assert!(matches!(frames.recv().await, Some(Input::Start)));
            command.send(Control::Talk).await.unwrap();
            assert!(matches!(frames.recv().await, Some(Input::End)));
            event.send(update(json!({"interimInputTranscription":{"text":"provisional"},"outputTranscription":{"text":"ignored"}}))).await.unwrap();
            event
                .send(update(json!({"inputTranscription":{"text":"show "}})))
                .await
                .unwrap();
            event
                .send(update(json!({"turnComplete":true})))
                .await
                .unwrap();
            event
                .send(update(json!({"inputTranscription":{"text":"me"}})))
                .await
                .unwrap();
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(run, reply) })
                .await
                .unwrap();
        assert_eq!(result.unwrap(), "show me");
        assert_eq!(states, ["listening", "processing"]);
        assert_eq!(previews, ["show ", "show me"]);
        assert!(frames.try_recv().is_err());
    }

    #[tokio::test]
    async fn interrupted_premature_and_oversized_transcripts_cannot_finish() {
        for content in [
            json!({"inputTranscription":{"text":"test"},"interrupted":true}),
            json!({"turnComplete":true}),
            json!({"inputTranscription":{"text":"x".repeat(4097)}}),
        ] {
            let (_command, mut commands) = mpsc::channel(1);
            let (event, mut events) = mpsc::channel(3);
            let (input, _frames) = mpsc::channel(3);
            event.try_send(Event::Ready).unwrap();
            event.try_send(update(content)).unwrap();
            let result = tokio::time::timeout(
                Duration::from_secs(2),
                record(
                    &mut commands,
                    &mut events,
                    &input,
                    |_| {},
                    |_| panic!("invalid preview"),
                    |_| Ok(()),
                ),
            )
            .await;
            assert!(result.unwrap().is_err());
        }
    }
}
