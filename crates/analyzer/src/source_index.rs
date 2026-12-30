//! Observed syntax and byte identity, independent of inferred runtime behavior.
use crate::{
    GraphNode, NodeKind, is_repository_path,
    resolver::{ImportResolver, Resolution},
};
use oxc_ast::ast::Expression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").expect("writing to a string");
    }
    hex
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceIndex {
    pub files: Vec<FileDigest>,
    pub sites: Vec<Observation>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub catalog: Option<Vec<crate::catalog::Fact>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub trace: Option<Vec<crate::trace::Fact>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub cycles: Option<Vec<crate::cycles::Layer>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileDigest {
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Observation {
    pub node_id: String,
    #[serde(deserialize_with = "crate::integer")]
    pub line: u64,
    pub detail: Detail,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Detail {
    ReceiverCall { receiver: String, method: String },
    RepositoryRequest { parameter: String, entity: String },
    TypeormFeature { entities: Vec<String> },
    TypeormRoot {},
}

impl SourceIndex {
    pub(crate) fn new(resolver: &ImportResolver, sites: impl Iterator<Item = Observation>) -> Self {
        let files = resolver
            .sources()
            .map(|(path, source)| FileDigest {
                file: path.to_owned(),
                sha256: digest(source.as_bytes()),
            })
            .collect();
        let mut sites: Vec<_> = sites.collect();
        sites.sort();
        Self {
            files,
            sites,
            catalog: None,
            trace: None,
            cycles: None,
        }
    }

    pub(crate) fn validate(&self, nodes: &HashMap<&str, &GraphNode>) -> Result<(), String> {
        let mut files = HashSet::new();
        for item in &self.files {
            if !files.insert(item.file.as_str())
                || !is_repository_path(&item.file)
                || item.sha256.len() != 64
                || !item
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err("Invalid source fingerprint".into());
            }
        }
        if let Some(facts) = &self.catalog {
            for fact in facts {
                if !files.contains(fact.file.as_str())
                    || fact.line == 0
                    || fact.line > 9_007_199_254_740_991
                    || !fact.valid_text()
                {
                    return Err("Invalid catalog fact or file".into());
                }
            }
        }
        if let Some(facts) = &self.trace {
            for fact in facts {
                if !files.contains(fact.file.as_str()) || !fact.valid() {
                    return Err("Invalid trace evidence".into());
                }
            }
        }
        if let Some(layers) = &self.cycles
            && (layers.iter().map(|l| l.scope).ne(crate::cycles::SCOPES)
                || !layers.iter().all(|l| l.valid(&files)))
        {
            return Err("Invalid cycle layers or evidence".into());
        }
        for site in &self.sites {
            let Some(node) = nodes.get(site.node_id.as_str()) else {
                return Err("Missing observation owner".into());
            };
            if site.line == 0
                || site.line > 9_007_199_254_740_991
                || !node.file.as_deref().is_some_and(|f| files.contains(f))
                || !match &site.detail {
                    Detail::ReceiverCall { receiver, method } => {
                        node.kind == NodeKind::Method && !receiver.is_empty() && !method.is_empty()
                    }
                    Detail::RepositoryRequest { parameter, entity } => {
                        matches!(
                            node.kind,
                            NodeKind::Module
                                | NodeKind::Controller
                                | NodeKind::Repository
                                | NodeKind::Service
                        ) && !parameter.is_empty()
                            && !entity.is_empty()
                    }
                    Detail::TypeormFeature { entities } => {
                        node.kind == NodeKind::Module && entities.iter().all(|e| !e.is_empty())
                    }
                    Detail::TypeormRoot {} => node.kind == NodeKind::Module,
                }
            {
                return Err("Invalid source observation".into());
            }
        }
        Ok(())
    }
}

// Require a direct value binding, including aliases. A familiar identifier alone is insufficient.
pub(crate) fn typeorm_origin(
    resolver: &ImportResolver,
    file: &str,
    expr: &Expression<'_>,
    name: &str,
) -> bool {
    let Expression::Identifier(id) = expr else {
        return false;
    };
    let Some(reference) = resolver.at_reference(file, id.span.start) else {
        return false;
    };
    let binding = resolver.import_for(reference);
    !binding.type_only
        && binding.specifier == "@nestjs/typeorm"
        && binding.exported_name == name
        && matches!(&binding.resolution, Resolution::ExternalSymbol{specifier,exported_name,..} if specifier=="@nestjs/typeorm" && exported_name==name)
}
