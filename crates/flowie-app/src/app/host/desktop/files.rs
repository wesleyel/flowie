use std::path::PathBuf;

use gpui::{Context, PathPromptOptions};

use crate::app::file_dialog;
use crate::app::host::{OpenSpec, PickedFile, SaveError, SaveSpec};
use crate::outline::Outline;

pub fn pick(
    spec: OpenSpec,
    cx: &mut Context<Outline>,
    on_pick: impl FnOnce(Vec<PickedFile>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: spec.multiple,
        prompt: Some(spec.prompt.into()),
    });
    cx.spawn(async move |this, cx| {
        let Some(paths) = file_dialog::choice(rx, &this, cx).await else { return };
        let picked = paths.into_iter().map(PickedFile::Path).collect();
        let _ = this.update(cx, |this, cx| on_pick(picked, this, cx));
    })
    .detach();
}

pub fn save(
    spec: SaveSpec,
    bytes: Vec<u8>,
    extra_images: Vec<(PathBuf, String)>,
    cx: &mut Context<Outline>,
    on_done: impl FnOnce(Result<String, SaveError>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let dir = dirs::desktop_dir().unwrap_or_else(|| PathBuf::from("."));
    let rx = cx.prompt_for_new_path(&dir, Some(&spec.file_name));
    cx.spawn(async move |this, cx| {
        let Some(path) = file_dialog::choice(rx, &this, cx).await else { return };
        let copy_images = || -> std::io::Result<()> {
            if extra_images.is_empty() {
                return Ok(());
            }
            let dir = path.parent().unwrap_or(std::path::Path::new(".")).join("images");
            std::fs::create_dir_all(&dir)?;
            for (from, name) in &extra_images {
                std::fs::copy(from, dir.join(name))?;
            }
            Ok(())
        };
        let outcome = match std::fs::write(&path, bytes) {
            Ok(()) => match copy_images() {
                Ok(()) => Ok(path.display().to_string()),
                Err(e) => Err(SaveError::Assets(e.to_string())),
            },
            Err(e) => Err(SaveError::Write(e.to_string())),
        };
        let _ = this.update(cx, |this, cx| on_done(outcome, this, cx));
    })
    .detach();
}
