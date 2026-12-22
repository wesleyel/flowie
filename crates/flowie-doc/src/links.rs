//! Parsing of external node links shared by the desktop hosts. No file
//! access, URL decoding, or lookup in a particular notebook happens here.
use flowie_core::{NodeId, ROOT};

/// How an external node link presents this visit, without editing saved folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeLinkExpansion {
    #[default]
    Keep,
    All,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeLink {
    pub id: NodeId,
    pub expand: NodeLinkExpansion,
}

impl NodeLink {
    /// Accept a stored UUID in the compact or standard dashed form. Match
    /// literally before any path normalization, rejecting extra parameters.
    pub fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once(':')?;
        if !scheme.eq_ignore_ascii_case("flowie") {
            return None;
        }
        let (raw, expand) = if let Some(authority) = rest.strip_prefix("//") {
            let (host, path) = authority.split_once('/')?;
            if !host.eq_ignore_ascii_case("node") {
                return None;
            }
            match path.split_once('?') {
                None => (path, NodeLinkExpansion::Keep),
                Some((id, "expand=keep")) => (id, NodeLinkExpansion::Keep),
                Some((id, "expand=all")) => (id, NodeLinkExpansion::All),
                Some((id, "expand=none")) => (id, NodeLinkExpansion::None),
                _ => return None,
            }
        } else {
            // Historical flowie:<full id> links do not accept query options.
            (rest, NodeLinkExpansion::Keep)
        };
        // NodeId::from_str also accepts nonstandard hyphen placement.
        let dashed = raw.len() == 36 && [8, 13, 18, 23].iter().all(|&i| raw.as_bytes()[i] == b'-');
        if raw.len() != 32 && !dashed {
            return None;
        }
        let id: NodeId = raw.parse().ok()?;
        (id != ROOT && !id.is_virtual()).then_some(Self { id, expand })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use NodeLinkExpansion::{All, Keep, None as Fold};

    #[test]
    fn mcp_links_use_the_stored_row_and_the_exact_expansion_parameter() {
        let id = "c239e043175d4aa28788a118eaf4eb92".parse::<NodeId>().unwrap();
        for (url, expand) in [
            (format!("flowie://node/{id}"), Keep),
            (format!("flowie://node/{id}?expand=keep"), Keep),
            (format!("flowie://node/{id}?expand=none"), Fold),
            ("FLOWIE://NODE/C239E043-175D-4AA2-8788-A118EAF4EB92?expand=all".into(), All),
            (format!("flowie:{id}"), Keep),
        ] {
            assert_eq!(NodeLink::parse(&url), Some(NodeLink { id, expand }));
        }
    }

    #[test]
    fn malformed_external_links_never_resolve_to_home_or_a_virtual_row() {
        let id = "c239e043175d4aa28788a118eaf4eb92";
        for url in [
            format!("flowie://node/{ROOT}"),
            format!("flowie://node/{}", flowie_core::tree::virtual_id(NodeId(1), NodeId(2))),
            "flowie://node/short".into(),
            "flowie://node/c239-e043175d-4aa2-8788-a118eaf4eb92".into(),
            format!("flowie://node/{id}/"),
            format!("flowie://node/../{id}"),
            format!("flowie://node/{id}%2f"),
            format!("flowie://node/{id}#fragment"),
            format!("flowie://node:42/{id}"),
            format!("flowie://user@node/{id}"),
            format!("flowie://file/{id}"),
            format!("file://node/{id}"),
            format!("flowie://node/{id}?expand=all&expand=none"),
            format!("flowie://node/{id}?expand=ALL"),
            format!("flowie://node/{id}?expand=keep#extra"),
            format!("flowie://node/{id}?action=delete"),
            format!("flowie://node/{id}?"),
            format!("flowie://node/{id}\n"),
            format!("flowie:{id}?expand=none"),
        ] {
            assert_eq!(NodeLink::parse(&url), None, "{url:?}");
        }
    }
}
