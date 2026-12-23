//! Persistence and timing for the native first-run flow.

use std::{io, path::Path, time::Duration};

use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

const VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub(crate) enum Step {
    Welcome,
    Appearance,
    Workspace,
    Agent { project: Uuid },
    Completed,
    Skipped,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Progress {
    version: u8,
    #[serde(flatten)]
    step: Step,
}

impl Progress {
    pub(crate) fn new(step: Step) -> Self {
        Self {
            version: VERSION,
            step,
        }
    }
}

/// An unfamiliar checkpoint must not prevent the workspace layout from loading.
pub(crate) fn deserialize_progress<'de, D>(decoder: D) -> Result<Option<Progress>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(decoder)?;
    Ok(serde_json::from_value::<Progress>(value)
        .ok()
        .filter(|progress| progress.version == VERSION))
}

pub(crate) fn first_step(
    progress: Option<Progress>,
    fresh: bool,
    can_offer: bool,
    project_exists: impl FnOnce(Uuid) -> bool,
) -> Option<Step> {
    if !can_offer {
        return None;
    }
    match progress.map(|progress| progress.step) {
        None => fresh.then_some(Step::Welcome),
        Some(Step::Completed | Step::Skipped) => None,
        Some(Step::Agent { project }) if !project_exists(project) => Some(Step::Workspace),
        step => step,
    }
}

pub(crate) fn is_fresh(data: &Path) -> io::Result<bool> {
    for file in [
        "accounts/workspace.json",
        "projects.json",
        "project-sessions.json",
    ] {
        if data.join(file).try_exists()? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Clone, Copy)]
pub(super) struct Entrance {
    pub(super) light: f32,
    pub(super) mark: f32,
    pub(super) aperture: f32,
    pub(super) copy: f32,
    pub(super) action: f32,
    pub(super) moving: bool,
}

impl Entrance {
    pub(super) fn at(elapsed: Duration) -> Self {
        let time = elapsed.as_secs_f32();
        Self {
            light: ease_out(time, 0.0, 1.4),
            mark: ease_out(time, 0.12, 0.46),
            aperture: ease_out(time, 0.36, 0.76),
            copy: ease_out(time, 0.56, 0.81),
            action: ease_out(time, 0.65, 0.90),
            moving: time < 1.4,
        }
    }
}

pub(super) fn ease_out(seconds: f32, start: f32, end: f32) -> f32 {
    let t = ((seconds - start) / (end - start)).clamp(0., 1.);
    1. - (1. - t).powi(3)
}

#[derive(Clone, Copy)]
pub(crate) struct SystemPreferences {
    pub(crate) reduce_motion: bool,
    pub(crate) high_contrast: bool,
}

#[cfg(windows)]
pub(crate) fn system_preferences() -> SystemPreferences {
    use std::{ffi::c_void, mem::size_of};
    use windows_sys::Win32::UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
        },
    };

    let mut animations = 0i32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..HIGHCONTRASTW::default()
    };
    // SAFETY: the SPI query receives an initialized, writable BOOL.
    let animation_read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animations as *mut i32).cast::<c_void>(),
            0,
        )
    };
    // SAFETY: the structure is initialized with its size and writable for the call.
    let contrast_read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&mut contrast as *mut HIGHCONTRASTW).cast::<c_void>(),
            0,
        )
    };
    SystemPreferences {
        reduce_motion: animation_read == 0 || animations == 0,
        high_contrast: contrast_read != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn system_preferences() -> SystemPreferences {
    use std::process::Command;
    let read_bool = |schema, key| {
        Command::new("gsettings")
            .args(["get", schema, key])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| match output.stdout.as_slice().trim_ascii() {
                b"true" => Some(true),
                b"false" => Some(false),
                _ => None,
            })
    };
    SystemPreferences {
        reduce_motion: read_bool("org.gnome.desktop.interface", "enable-animations") == Some(false),
        high_contrast: read_bool("org.gnome.desktop.a11y.interface", "high-contrast") == Some(true)
            || std::env::var("GTK_THEME").is_ok_and(|theme| theme.starts_with("HighContrast")),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn system_preferences() -> SystemPreferences {
    SystemPreferences {
        reduce_motion: true,
        high_contrast: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::WorkspaceState;

    #[test]
    fn legacy_layout_and_explicit_startup_take_precedence() -> io::Result<()> {
        let data = tempfile::tempdir()?;
        assert!(is_fresh(data.path())?);
        assert_eq!(first_step(None, true, true, |_| false), Some(Step::Welcome));
        assert_eq!(first_step(None, true, false, |_| false), None);
        std::fs::create_dir(data.path().join("accounts"))?;
        std::fs::write(data.path().join("accounts/workspace.json"), "{}")?;
        assert!(!is_fresh(data.path())?);
        assert_eq!(first_step(None, false, true, |_| false), None);
        Ok(())
    }

    #[test]
    fn resumable_checkpoints_preserve_an_existing_project_and_recover_a_removed_one() {
        let project = Uuid::new_v4();
        let step = Step::Agent { project };
        let saved = Some(Progress::new(step));
        assert_eq!(
            first_step(saved, false, true, |id| id == project),
            Some(step)
        );
        assert_eq!(
            first_step(saved, false, true, |_| false),
            Some(Step::Workspace)
        );
        for step in [Step::Completed, Step::Skipped] {
            assert_eq!(
                first_step(Some(Progress::new(step)), false, true, |_| false),
                None
            );
        }
    }

    #[test]
    fn workspace_keeps_its_preferences_with_foreign_or_malformed_progress() {
        for onboarding in [
            serde_json::json!({"version": 2, "step": "workspace"}),
            serde_json::json!({"version": 1, "step": "agent"}),
            serde_json::json!("damaged"),
        ] {
            let layout: WorkspaceState = serde_json::from_value(serde_json::json!({
                "appearance": "light",
                "onboarding": onboarding,
            }))
            .unwrap();
            assert_eq!(layout.appearance, crate::theme::Appearance::Light);
            assert!(layout.onboarding.is_none());
        }
        let mut layout = WorkspaceState::default();
        layout.onboarding = Some(Progress::new(Step::Appearance));
        let saved: WorkspaceState =
            serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
        assert_eq!(
            first_step(saved.onboarding, false, true, |_| false),
            Some(Step::Appearance)
        );
    }

    #[test]
    fn entrance_reaches_full_interaction_before_background_motion_stops() {
        let start = Entrance::at(Duration::ZERO);
        assert_eq!((start.copy, start.action), (0., 0.));
        let mark = Entrance::at(Duration::from_millis(460));
        assert_eq!(mark.mark, 1.);
        assert!((0. ..1.).contains(&mark.aperture));
        let ready = Entrance::at(Duration::from_millis(900));
        assert_eq!((ready.aperture, ready.copy, ready.action), (1., 1., 1.));
        assert!(ready.moving);
        assert!(!Entrance::at(Duration::from_millis(1400)).moving);
    }
}
