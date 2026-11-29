//! Import and export outline documents through the file picker.

use std::path::{Path, PathBuf};

use flowie_core::{io, ROOT};
use gpui::{Context, Window};

use super::{BlockSel, ExportMarkdown, ExportOpml, ExportText, Import, Outline};
use crate::app::host::{self, OpenSpec, PickedFile, SaveError, SaveSpec};
use crate::app::i18n::t;
use crate::overlays::palette::node_label;

#[derive(Debug, PartialEq, Eq)]
enum ImportSelection<'a> {
    Documents,
    Package(&'a Path),
    MultipleWithPackage,
}

fn import_selection(paths: &[PathBuf]) -> ImportSelection<'_> {
    match paths.iter().find(|path| crate::share::is_package(path)) {
        Some(path) if paths.len() == 1 => ImportSelection::Package(path),
        Some(_) => ImportSelection::MultipleWithPackage,
        None => ImportSelection::Documents,
    }
}

impl Outline {
    pub fn import(&mut self, _: &Import, _: &mut Window, cx: &mut Context<Self>) {
        host::files::pick(
            OpenSpec {
                accept: ".flowie,.md,.markdown,.opml,.txt,text/markdown,text/plain,application/xml,text/xml",
                prompt: t!("import.prompt"),
                multiple: true,
            },
            cx,
            |files, this, cx| {
                let paths: Vec<PathBuf> = files.iter().map(PickedFile::name_path).collect();
                match import_selection(&paths) {
                    ImportSelection::Documents => {}
                    ImportSelection::Package(_) => {
                        match files.into_iter().next() {
                            Some(PickedFile::Path(path)) => this.open_package_file(&path, cx),
                            Some(PickedFile::Bytes { name, bytes }) => this.open_package_bytes(&bytes, &name, cx),
                            None => {}
                        }
                        return;
                    }
                    ImportSelection::MultipleWithPackage => {
                        this.toast(t!("toast.import_package_alone"));
                        cx.notify();
                        return;
                    }
                }
                let documents = files
                    .into_iter()
                    .filter_map(|file| match file {
                        PickedFile::Path(p) => {
                            let content = std::fs::read_to_string(&p).ok()?;
                            let mut items = io::parse_any(&content);
                            this.resolve_item_images(&mut items, p.parent());
                            Some(items)
                        }
                        PickedFile::Bytes { bytes, .. } => {
                            let content = String::from_utf8(bytes).ok()?;
                            let mut items = io::parse_any(&content);
                            this.resolve_item_images(&mut items, None);
                            Some(items)
                        }
                    })
                    .collect();
                this.import_documents(documents, cx);
            },
        );
    }

    fn import_documents(&mut self, documents: Vec<Vec<io::Item>>, cx: &mut Context<Self>) {
        let count: usize = documents.iter().map(|items| io::Item::count(items)).sum();
        if count == 0 {
            self.toast(t!("toast.nothing_to_import"));
            cx.notify();
            return;
        }
        let (parent, index) = match self.editing_node().filter(|id| *id != self.zoom) {
            Some(id) => (self.ws.tree.parent(id), self.ws.tree.index_in_parent(id) + 1),
            None => (self.zoom, self.ws.tree.children(self.zoom).len()),
        };
        let mut top = Vec::new();
        for items in documents {
            top.extend(self.ws.tree.insert_items(parent, index + top.len(), &items));
        }
        self.edit = None;
        self.block = top.first().zip(top.last()).map(|(a, h)| BlockSel { anchor: *a, head: *h });
        self.toast(t!("toast.imported", count = count));
        self.commit_structure(None, cx);
    }

    /// What to export: the selected bullets, or everything on the current page.
    fn export_items(&self, opml: bool) -> (String, Vec<io::Item>) {
        let ids = if self.block.is_some() { self.targets() } else { self.ws.tree.children(self.zoom).to_vec() };
        let title = if self.zoom == ROOT { "Flowie".to_string() } else { node_label(self, self.zoom) };
        (title, if opml { self.ws.tree.to_opml_items(&ids) } else { self.ws.tree.to_items(&ids) })
    }

    fn export_with(&mut self, ext: &str, render: fn(&str, &[io::Item]) -> String, cx: &mut Context<Self>) {
        let (title, items) = self.export_items(ext == "opml");
        let content = render(&title, &items);
        let safe: String = title.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).take(60).collect();
        let file_name = format!("{safe}.{ext}");
        let mime = match ext {
            "opml" => "text/x-opml;charset=utf-8",
            "md" => "text/markdown;charset=utf-8",
            _ => "text/plain;charset=utf-8",
        };
        // Markdown refers to its images as `images/<name>` beside the file.
        let mut images = Vec::new();
        if ext == "md" {
            fn walk(items: &[io::Item], out: &mut Vec<String>) {
                for it in items {
                    if it.kind == flowie_core::BlockKind::Image && !it.image.is_empty() && !out.contains(&it.image) {
                        out.push(it.image.clone());
                    }
                    walk(&it.children, out);
                }
            }
            let mut names = Vec::new();
            walk(&items, &mut names);
            images = names.into_iter().filter_map(|n| Some((self.ws.image_dir.as_ref()?.path(&n)?, n))).collect();
        }
        host::files::save(SaveSpec { file_name, mime }, content.into_bytes(), images, cx, |outcome, this, cx| {
            let msg = match outcome {
                Ok(path) => t!("toast.exported", path = path),
                Err(SaveError::Assets(e)) => t!("image.export_images_failed", error = e),
                Err(SaveError::Write(e)) => t!("toast.export_failed", error = e),
            };
            this.toast(msg);
            cx.notify();
        });
    }

    pub fn export_opml(&mut self, _: &ExportOpml, _: &mut Window, cx: &mut Context<Self>) {
        self.export_with("opml", io::to_opml, cx);
    }

    pub fn export_markdown(&mut self, _: &ExportMarkdown, _: &mut Window, cx: &mut Context<Self>) {
        self.export_with("md", |_, items| io::to_markdown(items), cx);
    }

    pub fn export_text(&mut self, _: &ExportText, _: &mut Window, cx: &mut Context<Self>) {
        self.export_with("txt", |_, items| io::to_plain_text(items), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_must_be_selected_alone_for_import() {
        let package = PathBuf::from("shared.FLOWIE");
        let document = PathBuf::from("notes.md");
        assert_eq!(import_selection(std::slice::from_ref(&package)), ImportSelection::Package(&package));
        assert_eq!(import_selection(&[document.clone(), package.clone()]), ImportSelection::MultipleWithPackage);
        assert_eq!(import_selection(&[package, PathBuf::from("other.flowie")]), ImportSelection::MultipleWithPackage);
        assert_eq!(import_selection(&[document, PathBuf::from("outline.opml")]), ImportSelection::Documents);
    }
}
