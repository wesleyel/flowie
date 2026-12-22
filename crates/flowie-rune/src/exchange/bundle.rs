//! The package exporter follows mirrors, includes notes, and determines the
//! exact set of attachments. Use that same traversal to discover missing
//! browser reads, then encode only when all requested images are present.
use super::{PACKAGE_LIMIT, State};
use std::collections::{BTreeMap, BTreeSet};

pub(super) enum Bundle {
    Ready(Vec<u8>),
    Need(BTreeSet<String>),
}

pub(super) fn build(s: &State, mut files: BTreeMap<String, Vec<u8>>) -> Result<Bundle, String> {
    let mut missing = BTreeSet::new();
    let package = s
        .doc
        .export_package_with(s.root.as_deref(), true, true, "", |name| {
            let bytes = files.remove(name);
            if bytes.is_none() {
                missing.insert(name.to_string());
            }
            bytes
        })
        .map_err(|e| e.to_string())?;
    if !files.is_empty() {
        return Err(s.tr("The page changed. Please try again.", "页面已更改，请重试。").into());
    }
    if !missing.is_empty() {
        return Ok(Bundle::Need(missing));
    }
    let limit = s.tr("Package exceeds 256 MiB.", "图片包超过 256 MiB。");
    if package.manifest.stats.bytes > PACKAGE_LIMIT {
        return Err(limit.into());
    }
    let bytes = package.to_bytes();
    if bytes.len() as u64 > PACKAGE_LIMIT {
        return Err(limit.into());
    }
    Ok(Bundle::Ready(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::empty;
    use flowie_core::{images, package::Package};
    use rune::Tx;

    fn png() -> Vec<u8> {
        rune::encode_png_rgba8(40, 30, &[165; 40 * 30 * 4]).unwrap()
    }

    #[test]
    fn duplicate_images_travel_once_and_import_alongside_notes_in_one_undo() {
        let bytes = png();
        let blob = images::info(&bytes).unwrap();
        let mut s = empty();
        let id = s.doc.create(None, u32::MAX, "标题").unwrap().focus.unwrap().id;
        s.doc.set_note(&id, "备注").unwrap();
        s.doc.insert_stored_images(vec![blob.clone(), blob.clone()], Some(&id), None).unwrap();
        s.refresh(true);
        assert_eq!(s.rows.len(), 2);
        assert!(s.rows.iter().all(|r| r.image.is_some()));
        let Bundle::Need(names) = build(&s, BTreeMap::new()).unwrap() else { panic!("missing attachment") };
        assert_eq!(names, BTreeSet::from([blob.name.clone()]));
        let files = BTreeMap::from([(blob.name.clone(), bytes.clone())]);
        let Bundle::Ready(package) = build(&s, files).unwrap() else { panic!("incomplete package") };
        let package = Package::read(&package).unwrap();
        assert_eq!(package.images.len(), 1);
        assert_eq!(package.images[&blob.name], bytes);
        let mut dest = empty();
        assert!(dest.doc.import_stored_package(&package, None, true, Vec::new()).is_err());
        let result = dest.doc.import_stored_package(&package, None, true, vec![blob]);
        let mut tx = Tx::default();
        dest.import_result(result, &mut tx);
        assert_eq!(dest.rows.len(), 2);
        assert_eq!(dest.rows[0].text, "标题");
        assert_eq!(dest.rows[0].note, "备注");
        assert!(dest.rows.iter().all(|r| r.image.as_ref().is_some_and(|i| (i.width, i.height) == (40, 30))));
        dest.undo(&mut tx);
        assert!(dest.rows.is_empty());
    }

    #[test]
    fn invalid_metadata_and_late_reads_never_publish_a_partial_package() {
        let mut s = empty();
        let mut blob = images::info(&png()).unwrap();
        blob.name = "../current".into();
        assert!(s.doc.insert_stored_images(vec![blob], None, None).is_err());
        s.doc.create(None, u32::MAX, "text only").unwrap();
        s.refresh(true);
        assert_eq!(s.rows.len(), 1);
        assert!(build(&s, BTreeMap::from([("stale.png".into(), png())])).is_err());
        let Bundle::Ready(bytes) = build(&s, BTreeMap::new()).unwrap() else { panic!("unexpected attachment") };
        assert!(Package::read(&bytes).unwrap().images.is_empty());
    }
}
