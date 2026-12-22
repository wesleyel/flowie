//! Image file insertion, Markdown / plain-text / OPML import & export, and `.flowie` share
//! package operations.

use std::collections::HashSet;
use std::path::Path;

use flowie_core::images::{self, BlobInfo, ImageError};
use flowie_core::package::{compare_package, package_import_state, ExportMeta, ExportOptions, ImportOptions, Package, Person};
use flowie_core::store::ImportState;
use flowie_core::{io, markup, BlockKind, Caret, Item, NodeId, ROOT};

use super::{
    rows, EditOutcome, Error, ExportFormat, ImportOutcome, Outline, PackageConflictView, PackageInspection, PackagePreviewRow,
    PackageUpdatePreview,
};

impl Outline {
    fn image_target(&self, at: Option<&str>, page: Option<&str>) -> Result<(Option<NodeId>, NodeId), Error> {
        let at = at.map(|id| self.existing(id)).transpose()?.filter(|&node| node != ROOT);
        let page = if at.is_none() { self.page_root(page)? } else { ROOT };
        Ok((at, page))
    }

    /// Insert image files from `paths`: validates each file, stores it in `image_dir` when backed
    /// by a database, reuses `at` when `at` is a non-image non-mirror bullet (preserving its text
    /// as caption), inserts any remaining images after it (or at the end of `page`), unfolds the
    /// parent, commits as one undo step, and focuses the last inserted image bullet.
    pub fn insert_images(&mut self, paths: &[String], at: Option<&str>, page: Option<&str>) -> Result<EditOutcome, Error> {
        let (at_node, page_root) = self.image_target(at, page)?;
        let mut infos = Vec::with_capacity(paths.len());
        for path in paths {
            let meta = std::fs::metadata(path).map_err(|e| Error::Storage { message: format!("{path}: {e}") })?;
            if meta.len() > images::MAX_BYTES as u64 {
                return Err(Error::Storage { message: ImageError::TooLarge.to_string() });
            }
            let bytes = std::fs::read(path).map_err(|e| Error::Storage { message: format!("{path}: {e}") })?;
            let info = match &self.ws.image_dir {
                Some(dir) => dir.put(&bytes).map_err(|e| Error::Storage { message: e.to_string() })?,
                None => images::info(&bytes).map_err(|e| Error::Storage { message: e.to_string() })?,
            };
            infos.push(info);
        }

        self.commit_images(infos, at_node, page_root, true, None)
    }

    /// The browser stores and verifies the image files before handing their
    /// metadata to the same undoable operation as the native file picker.
    pub fn insert_stored_images(&mut self, infos: Vec<BlobInfo>, at: Option<&str>, page: Option<&str>) -> Result<EditOutcome, Error> {
        let (at_node, page_root) = self.image_target(at, page)?;
        self.commit_images(infos, at_node, page_root, true, None)
    }

    /// Editor paste / picker placement differs from the explicit caption API:
    /// insert after the anchor (last selected row or current editor), reusing
    /// only the active, empty plain bullet. Keep the original undo caret.
    pub fn insert_editor_images(
        &mut self,
        infos: Vec<BlobInfo>,
        anchor: Option<&str>,
        page: Option<&str>,
        before: Option<Caret>,
    ) -> Result<EditOutcome, Error> {
        let (at, page_root) = self.image_target(anchor, page)?;
        let reuse = at.is_some_and(|id| {
            let n = self.ws.tree.node(self.ws.tree.resolve(id));
            !id.is_virtual()
                && before.is_some_and(|c| c.node == id && !c.in_note)
                && n.kind == BlockKind::Bullet
                && n.text.is_empty()
                && !n.completed
                && !self.is_template(&id.to_string())
        });
        self.commit_images(infos, at, page_root, reuse, before)
    }

    fn commit_images(
        &mut self,
        infos: Vec<BlobInfo>,
        at_node: Option<NodeId>,
        page_root: NodeId,
        reuse_anchor: bool,
        before: Option<Caret>,
    ) -> Result<EditOutcome, Error> {
        if infos
            .iter()
            .any(|b| !images::is_name(&b.name) || b.size == 0 || b.size > images::MAX_BYTES as u64 || b.width == 0 || b.height == 0)
        {
            return Err(Error::Storage { message: "invalid stored image metadata".into() });
        }
        if infos.is_empty() {
            return Ok(EditOutcome::default());
        }
        Ok(self.tracked(false, |ws| {
            let (parent, mut index, mut reuse) = match at_node {
                Some(id) => {
                    let real = ws.tree.resolve(id);
                    let n = ws.tree.node(real);
                    let reuse = (reuse_anchor && n.kind != BlockKind::Image && n.mirror == ROOT).then_some(real);
                    (ws.tree.parent(real), ws.tree.index_in_parent(real) + 1, reuse)
                }
                None => {
                    let parent = ws.tree.source(page_root);
                    (parent, ws.tree.children(parent).len(), None)
                }
            };
            let mut last = None;
            for info in infos {
                let name = info.name.clone();
                ws.record_blob(info);
                let id = reuse.take().unwrap_or_else(|| {
                    let created = ws.tree.create_at(parent, index, "");
                    index += 1;
                    created
                });
                let mut node = ws.tree.node(id).clone();
                node.kind = BlockKind::Image;
                node.image = name;
                ws.tree.put(node);
                last = Some(id);
            }
            let last_id = last?;
            ws.tree.set_collapsed(parent, false);
            let after = Some(Caret::text(last_id, ws.tree.node(last_id).text.len()));
            ws.commit_with_imports(before, after, None);
            after
        }))
    }

    /// Export page `root` (`None`: Home) as Markdown, plain text, or OPML.
    pub fn export_text(&self, format: ExportFormat, root: Option<&str>) -> Result<String, Error> {
        let parent = self.page_root(root)?;
        let parent_src = self.ws.tree.source(parent);
        let roots = self.ws.tree.children(parent_src).to_vec();
        match format {
            ExportFormat::Markdown => Ok(io::to_markdown(&self.ws.tree.to_items(&roots))),
            ExportFormat::PlainText => Ok(io::to_plain_text(&self.ws.tree.to_items(&roots))),
            ExportFormat::Opml => {
                let title = if parent == ROOT {
                    "Flowie".to_string()
                } else {
                    let plain = rows::plain(&self.ws.tree, parent);
                    if plain.trim().is_empty() {
                        "Flowie".to_string()
                    } else {
                        plain
                    }
                };
                Ok(io::to_opml(&title, &self.ws.tree.to_opml_items(&roots)))
            }
        }
    }

    /// Import Markdown, indented plain text, or OPML at the end of `parent` (`None`: Home),
    /// unfolding `parent`, as one undo step.
    pub fn import_text(&mut self, content: &str, parent: Option<&str>) -> Result<ImportOutcome, Error> {
        let parent = self.page_root(parent)?;
        let items = io::parse_any(content);
        let count = Item::count(&items) as u32;
        if count == 0 {
            return Ok(ImportOutcome { count: 0, outcome: EditOutcome::default() });
        }
        let outcome = self.tracked(false, |ws| {
            let target = ws.tree.source(parent);
            let index = ws.tree.children(target).len();
            let roots = ws.tree.insert_items(target, index, &items);
            ws.tree.set_collapsed(parent, false);
            let after = roots.last().map(|&id| Caret::text(id, ws.tree.node(ws.tree.source(id)).text.len()));
            ws.commit_with_imports(None, after, None);
            after
        });
        Ok(ImportOutcome { count, outcome })
    }

    /// Export `root` (`None`: Home's top-level bullets; `Some(id)`: that bullet's subtree) to a
    /// `.flowie` share package at `dest_path`.
    pub fn export_package_to_path(
        &self,
        root: Option<&str>,
        dest_path: &str,
        include_completion: bool,
        include_notes: bool,
        include_images: bool,
        author_name: &str,
    ) -> Result<(), Error> {
        let package = self.export_package_with(root, include_completion, include_notes, author_name, |name| {
            if include_images {
                self.ws.image_dir.as_ref().and_then(|d| d.read(name).ok())
            } else {
                None
            }
        })?;
        let bytes = package.to_bytes();
        if let Some(dir) = Path::new(dest_path).parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| Error::Storage { message: e.to_string() })?;
        }
        std::fs::write(dest_path, bytes).map_err(|e| Error::Storage { message: e.to_string() })
    }

    /// Export using attachments supplied by a host without filesystem paths.
    pub fn export_package_with(
        &self,
        root: Option<&str>,
        include_completion: bool,
        include_notes: bool,
        author_name: &str,
        read: impl FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<Package, Error> {
        let parent = self.page_root(root)?;
        let tree = &self.ws.tree;
        let (roots, raw_title) = if parent == ROOT {
            (tree.children(ROOT).to_vec(), String::new())
        } else {
            (vec![tree.resolve(parent)], rows::plain(tree, parent))
        };
        if roots.is_empty() {
            return Err(Error::Storage { message: "there is nothing to export".into() });
        }
        let title = if raw_title.trim().is_empty() { "Flowie".to_string() } else { raw_title.trim().to_string() };
        let meta = ExportMeta {
            title,
            author: Person { name: author_name.trim().to_string(), ..Default::default() },
            app: format!("Flowie {}", env!("CARGO_PKG_VERSION")),
            ..Default::default()
        };
        let opts = ExportOptions { include_completed: include_completion };
        let mut package = Package::export_with(tree, &roots, opts, meta, read);
        if !include_notes {
            package = package.without_notes();
        }
        Ok(package)
    }

    fn read_package(&self, path: &str) -> Result<Package, Error> {
        let bytes = std::fs::read(path).map_err(|e| Error::Storage { message: format!("{path}: {e}") })?;
        Package::read(&bytes).map_err(|e| Error::Storage { message: e.to_string() })
    }

    fn store_package_images(&self, package: &Package) -> Result<Vec<BlobInfo>, Error> {
        match &self.ws.image_dir {
            Some(dir) => package.write_images(dir).map_err(|e| Error::Storage { message: e.to_string() }),
            None => {
                package.images.values().map(|bytes| images::info(bytes).map_err(|e| Error::Storage { message: e.to_string() })).collect()
            }
        }
    }

    /// Inspect a `.flowie` package at `path` and compute its three-way merge preview against this
    /// outline.
    pub fn inspect_package_at_path(&self, path: &str) -> Result<PackageInspection, Error> {
        let package = self.read_package(path)?;
        self.inspect_package(&package)
    }

    /// Inspect a validated package from a picker or browser without saving
    /// attachments or altering the import history.
    pub fn inspect_package(&self, package: &Package) -> Result<PackageInspection, Error> {
        if let Some(writer) = &self.ws.writer {
            writer.flush().map_err(|message| Error::Storage { message })?;
        }
        let comparison = compare_package(package, &self.ws.tree, &self.ws.imports, self.db_path.as_deref())
            .map_err(|e| Error::Storage { message: e.to_string() })?;

        let preview_items = package.preview_items(40, 2);
        fn collect_preview(items: &[Item], depth: u16, out: &mut Vec<PackagePreviewRow>) {
            for item in items {
                if out.len() >= 40 {
                    return;
                }
                out.push(PackagePreviewRow { depth, text: markup::plain_text(&item.text) });
                collect_preview(&item.children, depth + 1, out);
            }
        }
        let mut preview = Vec::new();
        collect_preview(&preview_items, 0, &mut preview);

        let tree = &self.ws.tree;
        let update = comparison.update.as_ref().filter(|plan| !plan.is_empty()).map(|plan| {
            let conflicts = plan
                .conflicts
                .iter()
                .filter_map(|&id| {
                    Some(PackageConflictView {
                        id: id.to_string(),
                        mine: markup::plain_text(&tree.get(id)?.text),
                        theirs: markup::plain_text(&package.update_conflict(plan, id)?.text),
                    })
                })
                .collect();
            PackageUpdatePreview {
                changed: plan.changed.len() as u32,
                added: plan.added.len() as u32,
                removed: plan.removed.len() as u32,
                deleted_here: plan.deleted_here as u32,
                conflicts,
            }
        });

        Ok(PackageInspection {
            title: package.manifest.title.clone(),
            author: package.manifest.exported_by.name.clone(),
            node_count: package.outline.nodes.len() as u32,
            image_count: package.images.len() as u32,
            preview,
            already_imported: comparison.already,
            update,
        })
    }

    /// Import a `.flowie` package from `path` at the end of `parent` (`None`: Home), keeping
    /// package IDs on first import or generating fresh IDs when already imported, as one undo step.
    pub fn import_package_at_path(&mut self, path: &str, parent: Option<&str>, keep_completion: bool) -> Result<ImportOutcome, Error> {
        let parent = self.page_root(parent)?;
        let package = self.read_package(path)?;
        self.import_package_with(&package, parent, keep_completion, |doc| doc.store_package_images(&package))
    }

    /// Import a validated package after the host has durably stored every
    /// attachment, in the same name order as the package's images.
    pub fn import_stored_package(
        &mut self,
        package: &Package,
        parent: Option<&str>,
        keep_completion: bool,
        blobs: Vec<BlobInfo>,
    ) -> Result<ImportOutcome, Error> {
        let parent = self.page_root(parent)?;
        Self::check_attachments(package, &blobs)?;
        self.import_package_with(package, parent, keep_completion, |_| Ok(blobs))
    }

    fn check_attachments(package: &Package, blobs: &[BlobInfo]) -> Result<(), Error> {
        if package.images.len() != blobs.len()
            || package.images.iter().zip(blobs).any(|((name, bytes), b)| {
                *name != b.name
                    || b.size != bytes.len() as u64
                    || !matches!(images::sniff(bytes), Some((_, mime, w, h)) if mime == b.mime && (w, h) == (b.width, b.height))
            })
        {
            return Err(Error::Storage { message: "stored images do not match the package".into() });
        }
        Ok(())
    }

    fn import_package_with(
        &mut self,
        package: &Package,
        parent: NodeId,
        keep_completion: bool,
        store: impl FnOnce(&Self) -> Result<Vec<BlobInfo>, Error>,
    ) -> Result<ImportOutcome, Error> {
        self.flush()?;
        let comparison = compare_package(package, &self.ws.tree, &self.ws.imports, self.db_path.as_deref())
            .map_err(|e| Error::Storage { message: e.to_string() })?;
        let blobs = store(self)?;
        let count = package.outline.nodes.len() as u32;
        let already = comparison.already;
        let before_comp = comparison.before;

        let outcome = self.tracked(false, |ws| {
            for blob in blobs {
                ws.record_blob(blob);
            }
            let target = ws.tree.source(parent);
            let index = ws.tree.children(target).len();
            let opts = ImportOptions { fresh_ids: already, keep_completion };
            let (roots, id_map) = package.insert_into_mapped(&mut ws.tree, target, index, opts);
            ws.tree.set_collapsed(parent, false);
            let before = if already { ImportState { roots: roots.clone(), ..Default::default() } } else { before_comp };
            let after_state = package_import_state(package, &id_map, flowie_core::tree::now_millis());
            let focus = roots.first().map(|&id| Caret::text(id, ws.tree.node(ws.tree.source(id)).text.len()));
            ws.commit_with_imports(None, focus, Some((before, after_state)));
            focus
        });
        Ok(ImportOutcome { count, outcome })
    }

    /// Apply a three-way update from the `.flowie` package at `path`, taking the package's side
    /// for conflicts listed in `take_theirs`, as one undo step.
    pub fn update_package_at_path(&mut self, path: &str, take_theirs: &[String]) -> Result<EditOutcome, Error> {
        let package = self.read_package(path)?;
        self.update_package_with(&package, take_theirs, |doc| doc.store_package_images(&package))
    }

    /// Apply a reviewed update using the same attachment contract as
    /// `import_stored_package`. The merge and its baseline form one undo step.
    pub fn update_stored_package(&mut self, package: &Package, take_theirs: &[String], blobs: Vec<BlobInfo>) -> Result<EditOutcome, Error> {
        Self::check_attachments(package, &blobs)?;
        self.update_package_with(package, take_theirs, |_| Ok(blobs))
    }

    fn update_package_with(
        &mut self,
        package: &Package,
        take_theirs: &[String],
        store: impl FnOnce(&Self) -> Result<Vec<BlobInfo>, Error>,
    ) -> Result<EditOutcome, Error> {
        self.flush()?;
        let comparison = compare_package(package, &self.ws.tree, &self.ws.imports, self.db_path.as_deref())
            .map_err(|e| Error::Storage { message: e.to_string() })?;
        let Some(plan) = comparison.update.as_ref() else {
            return Err(Error::Storage { message: "this package has no update to apply".into() });
        };
        if plan.is_empty() {
            return Ok(EditOutcome::default());
        }
        let blobs = store(self)?;
        let take_theirs_set: HashSet<NodeId> = take_theirs.iter().filter_map(|s| s.parse().ok()).collect();
        let before = comparison.before;

        Ok(self.tracked(false, |ws| {
            for blob in blobs {
                ws.record_blob(blob);
            }
            package.apply_update(&mut ws.tree, plan, &take_theirs_set);
            for &id in &plan.removed {
                ws.tree.trash(id);
            }
            let after_state = package_import_state(package, plan.id_map(), flowie_core::tree::now_millis());
            ws.commit_with_imports(None, None, Some((before, after_state)));
            None
        }))
    }
}
