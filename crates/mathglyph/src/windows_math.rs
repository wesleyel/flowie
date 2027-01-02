//! Windows-only, local installed Cambria Math resolver.
//!
//! Ask DirectWrite's installed system collection for this exact family; do
//! not enumerate paths, inspect Office private directories, use a custom or
//! downloadable font collection, or acquire fonts from the network. The
//! selected regular face's physical file and TTC face index come from DWrite,
//! and its loader MUST be the built-in local-file loader. Read the font into
//! private process memory for ttf-parser. No file is copied to disk, embedded
//! in exports, transmitted, or packaged with Flowie.
//!
//! https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefactory-getsystemfontcollection
//! https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontface-getfiles
//! https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nn-dwrite-idwritelocalfontfileloader
//! https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontfilestream-readfilefragment

use std::{ffi::c_void, ptr, slice};

use windows::{
    core::{w, Interface, BOOL},
    Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFontFileStream, IDWriteLocalFontFileLoader, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_SIMULATIONS_NONE, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    },
};

const MAX_LOCAL_FONT_BYTES: usize = 32 * 1024 * 1024;

/// Open the selected installed font file and return its *actual* face index.
/// The caller separately validates the face's internal names and MATH table
/// before accepting it. Any OS/access/format failure makes it unavailable.
pub(crate) fn local_cambria() -> Option<(Vec<u8>, u32)> {
    // DWrite's factory is thread-safe. No application font collection,
    // font-service downloads or arbitrary filesystem access is performed.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, true).ok()?;
        let collection = collection?;
        let mut family_index = 0;
        let mut exists = BOOL(0);
        collection.FindFamilyName(w!("Cambria Math"), &mut family_index, &mut exists).ok()?;
        if !exists.as_bool() {
            return None;
        }
        let family = collection.GetFontFamily(family_index).ok()?;
        let font = family.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL).ok()?;
        let face = font.CreateFontFace().ok()?;
        if face.GetSimulations() != DWRITE_FONT_SIMULATIONS_NONE || face.IsSymbolFont().as_bool() {
            return None;
        }
        let index = face.GetIndex();

        // DirectWrite AddRefs the returned files. windows-rs owns/releases
        // the COM pointer; only a single-file OpenType font/collection is
        // supported. Never guess TTC face zero or infer the file path.
        let mut count = 0;
        face.GetFiles(&mut count, None).ok()?;
        if count != 1 {
            return None;
        }
        let mut files = [None];
        face.GetFiles(&mut count, Some(files.as_mut_ptr())).ok()?;
        if count != 1 {
            return None;
        }
        let file = files[0].as_ref()?;
        let loader = file.GetLoader().ok()?.cast::<IDWriteLocalFontFileLoader>().ok()?;
        let mut key = ptr::null_mut::<c_void>();
        let mut key_size = 0;
        file.GetReferenceKey(&mut key, &mut key_size).ok()?;
        if key.is_null() || key_size == 0 {
            return None;
        }
        // The reference key is valid while the file remains alive. The cast
        // above rejects remote/custom font loaders before obtaining a stream.
        let stream = loader.CreateStreamFromKey(key, key_size).ok()?;
        let size = usize::try_from(stream.GetFileSize().ok()?).ok()?;
        if !(12..=MAX_LOCAL_FONT_BYTES).contains(&size) {
            return None;
        }

        let mut start = ptr::null_mut::<c_void>();
        let mut context = ptr::null_mut::<c_void>();
        stream.ReadFileFragment(&mut start, 0, size as u64, &mut context).ok()?;
        // Release exactly once even on early failure. DWrite guarantees a
        // fragment of the requested size until ReleaseFileFragment.
        struct Fragment<'a> {
            stream: &'a IDWriteFontFileStream,
            context: *mut c_void,
        }
        impl Drop for Fragment<'_> {
            fn drop(&mut self) {
                unsafe { self.stream.ReleaseFileFragment(self.context) }
            }
        }
        let _fragment = Fragment { stream: &stream, context };
        if start.is_null() {
            return None;
        }
        let bytes = slice::from_raw_parts(start.cast::<u8>(), size).to_vec();
        Some((bytes, index))
    }
}
