use super::*;
use std::{path::PathBuf, process::ExitCode};
use tauri::{Emitter, LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};

struct Link(mpsc::Sender<Input>);

pub(crate) async fn select_google_client() -> crate::error::Result<PathBuf> {
    pick_file(false).await
}

pub(super) async fn select_skill() -> crate::error::Result<PathBuf> {
    pick_file(true).await
}

async fn pick_file(skill: bool) -> crate::error::Result<PathBuf> {
    use crate::error::Error;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::{
        Win32::UI::Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_FILEMUSTEXIST,
            OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        core::w,
    };
    tokio::task::spawn_blocking(move || {
        let mut file = vec![0u16; 32768];
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            lpstrTitle: if skill {
                w!("Select SKILL.md in a local skill folder")
            } else {
                w!("Select a Google Desktop OAuth client JSON file")
            },
            lpstrFilter: if skill {
                w!("Skill manifest\0SKILL.md\0")
            } else {
                w!("OAuth client JSON\0*.json\0")
            },
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT,
            ..Default::default()
        };
        // The dialog borrows the buffer only for this synchronous call.
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            return Err(if unsafe { CommDlgExtendedError() } == 0 {
                Error::Cancelled
            } else {
                Error::Turn("Could not open the file picker.")
            });
        }
        let length = file
            .iter()
            .position(|&unit| unit == 0)
            .ok_or(Error::Turn("Invalid file selection."))?;
        Ok(PathBuf::from(OsString::from_wide(&file[..length])))
    })
    .await
    .map_err(|_| Error::Turn("File selection failed."))?
}
#[tauri::command]
fn dispatch(link: tauri::State<'_, Link>, input: Input) -> Result<(), String> {
    link.0
        .try_send(input)
        .map_err(|_| "Assistant busy or disconnected".into())
}

fn fit(x: i32, left: i32, available: u32, width: u32) -> i32 {
    let lo = i64::from(left);
    let hi = lo + i64::from(available.saturating_sub(width));
    i64::from(x).clamp(lo, hi.min(i64::from(i32::MAX))) as i32
}

#[tauri::command]
async fn layout(
    window: WebviewWindow,
    mode: String,
    pin: bool,
    position: Option<[i32; 2]>,
) -> Result<[i32; 2], String> {
    let apply = || -> tauri::Result<[i32; 2]> {
        let old = window.outer_position()?;
        if mode == "drag" {
            window.start_dragging()?;
            return Ok([old.x, old.y]);
        }
        if mode == "minimize" {
            window.minimize()?;
            return Ok([old.x, old.y]);
        }
        if mode == "restore" {
            window.unminimize()?;
            return Ok([old.x, old.y]);
        }
        if mode == "quit" {
            window.destroy()?;
            return Ok([old.x, old.y]);
        }
        let small = mode == "orb";
        if window.is_maximized()? {
            window.unmaximize()?;
        }
        let scale = window.scale_factor()?;
        let mut pos = position.unwrap_or([old.x, old.y]);
        let monitor = window
            .available_monitors()?
            .into_iter()
            .find(|m| {
                let r = m.work_area();
                fit(pos[0], r.position.x, r.size.width, 1) == pos[0]
                    && fit(pos[1], r.position.y, r.size.height, 1) == pos[1]
            })
            .or(window.current_monitor()?);
        window.set_always_on_top(pin && small)?;
        window.set_min_size(None::<LogicalSize<u32>>)?;
        window.set_resizable(!small)?;
        // The undecorated shadow adds a rectangular frame around the floating orb.
        window.set_shadow(!small)?;
        window.set_decorations(!small)?;
        if let Some(m) = monitor {
            let r = m.work_area();
            let (w, h) = if small { (164., 164.) } else { (1080., 720.) };
            let width = ((w * m.scale_factor()) as u32).min(r.size.width);
            let height = ((h * m.scale_factor()) as u32).min(r.size.height);
            window.set_size(PhysicalSize::new(width, height))?;
            if !small {
                if i64::from(pos[0]) + i64::from(width)
                    > i64::from(r.position.x) + i64::from(r.size.width)
                {
                    pos[0] =
                        pos[0].saturating_sub(width.saturating_sub((164. * scale) as u32) as i32);
                }
                pos[1] = pos[1].saturating_sub((height / 3) as i32);
            }
            pos = [
                fit(pos[0], r.position.x, r.size.width, width),
                fit(pos[1], r.position.y, r.size.height, height),
            ];
            window.set_position(PhysicalPosition::new(pos[0], pos[1]))?;
        }
        if !small {
            window.set_min_size(Some(LogicalSize::new(610, 480)))?;
        }
        Ok([old.x, old.y])
    };
    apply().map_err(|_| "Window layout unavailable".into())
}

pub(super) fn profiling() -> bool {
    cfg!(debug_assertions) && std::env::var("JARVIS_GUI_PROFILE").as_deref() == Ok("1")
}
#[tauri::command]
fn probe(stats: Option<[u32; 6]>) -> bool {
    if !profiling() {
        return false;
    }
    if let Some([ready, fps10, orb, expanded, restored, task]) = stats {
        eprintln!(
            "GUI ready_ms={ready} idle_fps_x10={fps10} orb_width={orb} workspace_width={expanded} restored={restored} arithmetic_ms={task}"
        );
    }
    true
}

pub(super) fn start(config: Config, access: Access) -> tauri::Result<()> {
    let (tx, rx) = mpsc::channel(8);
    let (shutdown, quit) = watch::channel(false);
    let app = tauri::Builder::default()
        .manage(Link(tx))
        .invoke_handler(tauri::generate_handler![dispatch, layout, probe])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.emit("closing", ());
            }
        })
        .build(tauri::generate_context!())?;
    // Configured windows are created on RunEvent::Ready, after build().
    let handle = app.handle().clone();
    let view: View = Arc::new(move |event| {
        let _ = handle.emit_to("main", "assistant", event);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let backend = std::thread::Builder::new()
        .name("assistant".into())
        .spawn(move || {
            runtime.block_on(VIEW.scope(view.clone(), serve(config, access, rx, quit, view)))
        })?;
    app.run_return(|_, _| {});
    shutdown.send_replace(true);
    let _ = backend.join();
    Ok(())
}
pub(crate) fn launch(path: Option<PathBuf>, access: Access) -> ExitCode {
    let config = path
        .map_or_else(Config::path, Ok)
        .and_then(|p| Config::load(&p));
    if config.is_ok_and(|cfg| start(cfg, access).is_ok()) {
        return ExitCode::SUCCESS;
    }
    eprintln!("Desktop startup failed. Check configuration and WebView2.");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_edges_and_scaled_bounds() {
        assert_eq!(fit(-2000, -1920, 1920, 246), -1920);
        assert_eq!(fit(-50, -1920, 1920, 246), -246);
        assert_eq!(fit(999, 0, 600, 1200), 0);
    }
}
