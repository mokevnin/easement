use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::check::RuleId;
use crate::decision::Grant;
use crate::lang::registry;
use anyhow::{Context, Result, anyhow, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_norway::Value;

mod expand;
mod schema;
mod validate;

pub use expand::{Expansion, field_key, is_pattern};
pub use schema::schema_text;
pub use validate::closest;
use validate::unknown_component;

pub const DEFAULT_CONFIG: &str = "easement.yml";
pub const DEFAULT_BASELINE: &str = "easement.baseline.yml";

/// The pattern in `may_use_external` and `forbid_external` that stands for the
/// standard library of the importing file's language, as its registry entry
/// tells it.
pub const STD: &str = "$std";

/// Configuration of the easement architecture quality gate.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = schema::config_schema_extras)]
pub struct Config {
    /// Config format version.
    #[schemars(extend("const" = 1))]
    pub version: u32,
    /// Named parts of the system and the paths they cover.
    #[schemars(extend("minProperties" = 1))]
    pub components: BTreeMap<String, Component>,
    /// Named sets of components, each a list of component names and globs over them
    /// (`drivers: [api-*, runner, cli]`), never another set. A list of components names a
    /// set as `'@drivers'`; a set no list or rule key names fails as `unmatched`.
    #[serde(default)]
    pub sets: BTreeMap<String, Vec<String>>,
    /// Components every other component may depend on. As in every list of components, an
    /// item may be a glob over component names (`'ee-*'`) or a set (`'@drivers'`); one that
    /// covers no component fails as `unmatched`.
    #[serde(default)]
    pub common: Vec<String>,
    /// Per component: what it may depend on and use. A key may be a glob over component
    /// names (`'api-*'`) or a set (`'@drivers'`): its rule is the rule of each component it
    /// covers. A component two keys cover fails to load.
    #[serde(default)]
    pub rules: BTreeMap<String, Rule>,
    /// Names that no checked file may use, components and files that belong to none alike,
    /// as `module.Name`: the module by its path or by the end of it, cut where its language
    /// cuts module names (`example.com/app/tags.DeleteIn` or `tags.DeleteIn`,
    /// `client::Client`), a member after its type (`ent.Client.Query`).
    /// A component's own `forbid_symbol` adds to it. An item may carry its own reason,
    /// `allow`: the components that may use the name all the same, and `allow_in`: the
    /// paths whose files may.
    #[serde(default)]
    pub forbid_symbol: Vec<ForbiddenName>,
    /// External modules that no checked file may use, components and files that belong to
    /// none alike; a pattern covers submodules (lodash covers lodash/fp) and `$std` stands
    /// for the standard library of the importing file's language. A component's own
    /// `forbid_external` adds to it, and a component whose `may_use_external` lists a module
    /// an item forbids it fails to load. An item may carry its own reason, `allow`: the
    /// components that may use the module all the same, and `allow_in`: the paths whose
    /// files may.
    #[serde(default)]
    pub forbid_external: Vec<ForbiddenName>,
    /// Globs of paths to skip.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Globs of files (generated code) that stay in the graph as targets, so components can
    /// own them and rules can allow or forbid importing them, but are never checked as the
    /// source of a dependency. `exclude` wins over it.
    #[serde(default)]
    pub target_only: Vec<String>,
    /// Path of the baseline file, default easement.baseline.yml.
    #[serde(default)]
    pub baseline: Option<PathBuf>,
    /// Fail on dependency cycles between components: true for all, or a list of components,
    /// which may name them by glob (`'api-*'`) or by set (`'@drivers'`).
    #[serde(default)]
    pub no_cycles: NoCycles,
    /// What `must_not_reach` follows: `files` (the default) takes an import for everything
    /// its file imports; `symbols` follows the definitions a call references, so calling
    /// one pure method does not reach what another method of its file uses. A file the
    /// index gave no ranges keeps reaching as a whole.
    #[serde(default)]
    pub reach: Reach,
    /// Components from the top layer to the bottom one: a layer may depend on any layer below
    /// it, never on one above. A list in place of a name holds sibling components of one
    /// layer, which do not depend on each other; {name, closed: true} is a layer the ones
    /// above cannot reach past. A glob or a set in place of a name holds the siblings it
    /// covers; a closed layer must cover one component.
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// Fail on checked files that belong to no component, except those matching `unowned`.
    #[serde(default)]
    pub strict: bool,
    /// Globs of files and directories that may belong to no component in strict mode.
    #[serde(default)]
    pub unowned: Vec<String>,
    /// Evidence gaps the policy accepts as a decision about the code, each with its `kind`,
    /// the gap of the report it accepts, and the reason: `{ kind: uncovered, files: tools/**,
    /// because: … }` accepts source files no indexer covers (globs), and `{ kind:
    /// unresolved_imports, file: src/i18n.ts, specifier: "./locales/*.json", because: … }`
    /// every import of that file, written so, whose target is computed at run time. An
    /// accepted gap no longer counts against the verdict of `check` but is still listed in
    /// the report, under `accepted_gaps`. Files whose indexer cannot run on this platform are
    /// never accepted. An entry that accepts nothing fails as `unmatched` at its line.
    #[serde(default)]
    pub accepted_gaps: Vec<AcceptedEntry>,
    /// Settings of an indexer, by the language it reads: `go: { tags: [race] }` indexes Go
    /// files behind `//go:build race` too (files behind other tags are not built, so they
    /// count as not covered). An unknown language or setting fails.
    #[serde(default)]
    pub indexers: crate::lang::registry::IndexerSettings,
    /// `auto` puts the test files of every language (`*_test.go`, `*.test.ts`, `test_*.py`,
    /// `*Test.java`, …) into a component named `tests`, which `rules.tests` can restrict.
    /// Without such a rule tests may import anything.
    #[serde(default)]
    pub tests: Option<TestsMode>,
    /// Files the program starts from (cmd/**, src/main.ts). With it, a checked file of a
    /// component that no chain of imports from them, from a test or from a file of no
    /// component reaches fails as unused. A language whose import graph misses uses is not
    /// judged, and the report says so.
    #[serde(default)]
    pub entry: Vec<String>,
    /// A Markdown file with a Mermaid graph or flowchart of the components (or a .mmd file).
    /// A dependency between components the diagram has no arrow for fails as diagram. Nodes
    /// match components by id or label.
    #[serde(default)]
    pub diagram: Option<PathBuf>,
    /// Every external module a file imports has to be a dependency of the nearest
    /// package.json, go.mod or Cargo.toml above it, else it fails as undeclared. Other
    /// languages are not checked.
    #[serde(default)]
    pub manifests: bool,
    /// Manifests are checked files: each dependency a `Cargo.toml`, `package.json` or `go.mod`
    /// declares is a dependency of the component that owns it, on a package of the project or
    /// on an external module, so the rules apply to it. A dev-dependency is test code, which
    /// `tests: auto` takes. Other manifests are not read yet.
    #[serde(default)]
    pub packages: bool,
    /// Rules whose violations are reported as warnings and do not fail the check. Mistakes in
    /// the config, unmatched and example, cannot be listed; unused-allowance can.
    #[serde(default)]
    #[schemars(schema_with = "schema::warn_schema")]
    pub warn: Vec<String>,
    /// Policy examples: proposed dependencies, or uses of a name, with the decision each
    /// must get, judged by every `check` without any code that writes them. One that gets
    /// another decision fails as `example` at its line, so a later grant cannot silently
    /// undo a prohibition. Paths are relative to the root and need not exist; a source or
    /// a target path no component owns cannot be judged and fails. `extends` joins the lists.
    #[serde(default)]
    pub examples: Vec<Example>,
    /// What the globs and sets expanded to, and where each expanded name is written.
    #[serde(skip)]
    #[schemars(skip)]
    pub expansion: Expansion,
}

/// A policy example: a proposed dependency, or a use of a name, and the decision it
/// must get.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Example {
    /// The file that would hold the import, or use the name.
    pub from: String,
    /// The path it would import; or `external`, or `symbol`.
    #[serde(default)]
    pub to: Option<String>,
    /// The external module it would import; or `to`, or `symbol`.
    #[serde(default)]
    pub external: Option<String>,
    /// The name it would use, as `forbid_symbol` writes it (`example.com/app/ent.Client`,
    /// a member after its type: `ent.Client.Query`); or `to`, or `external`. Judged by
    /// `forbid_symbol` from the paths alone, so the name need not exist.
    #[serde(default)]
    pub symbol: Option<String>,
    /// The file that defines `symbol`, so that the `public_symbols` of its component
    /// judge it too; without it they are not consulted.
    #[serde(default)]
    pub defined_in: Option<String>,
    /// The decision it must get.
    pub expect: Expect,
    /// The rule that must reject it, when the reason matters; without it any rejection
    /// satisfies `rejected`.
    #[serde(default)]
    pub rule: Option<ExampleRule>,
    /// Why the policy must decide so; shown when it does not.
    #[serde(default)]
    pub because: Option<String>,
}

/// The decision a policy example must get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Expect {
    Allowed,
    Rejected,
}

impl Expect {
    pub fn as_str(self) -> &'static str {
        match self {
            Expect::Allowed => "allowed",
            Expect::Rejected => "rejected",
        }
    }
}

/// The rules that can reject one dependency or one use of a name, and so a policy
/// example.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExampleRule {
    Dependency,
    Privacy,
    Isolation,
    External,
    Symbol,
}

impl ExampleRule {
    pub fn id(self) -> RuleId {
        match self {
            ExampleRule::Dependency => RuleId::Dependency,
            ExampleRule::Privacy => RuleId::Privacy,
            ExampleRule::Isolation => RuleId::Isolation,
            ExampleRule::External => RuleId::External,
            ExampleRule::Symbol => RuleId::Symbol,
        }
    }
}

/// The scan-relevant part of the policy ([`Config::scan_policy`]): what the
/// scan of the project reads from it, and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanPolicy {
    pub exclude: Vec<String>,
    pub target_only: Vec<String>,
    pub indexers: crate::lang::registry::IndexerSettings,
    pub reach: Reach,
    pub packages: bool,
    pub tests: bool,
    /// Whether any rule needs the uses of names, not only the imports.
    pub uses_symbols: bool,
    /// The names `forbid_symbol` lists, without the qualifier.
    pub watched_symbols: BTreeSet<String>,
    /// Whether a rule sets `allow_implementers`, which reads the declarations an
    /// index gives no relations.
    pub implementations: bool,
}

impl ScanPolicy {
    /// The keys of the policy that make `other` scan differently, in the order
    /// of the fields; empty when one graph serves both.
    pub fn differences(&self, other: &Self) -> Vec<&'static str> {
        // Every field, so that a new one cannot be left out.
        let Self {
            exclude,
            target_only,
            indexers,
            reach,
            packages,
            tests,
            uses_symbols,
            watched_symbols,
            implementations,
        } = self;
        let mut keys = Vec::new();
        let mut differ = |key, differs: bool| {
            if differs {
                keys.push(key);
            }
        };
        differ("exclude", *exclude != other.exclude);
        differ("target_only", *target_only != other.target_only);
        differ("indexers", *indexers != other.indexers);
        differ("reach", *reach != other.reach);
        differ("packages", *packages != other.packages);
        differ("tests", *tests != other.tests);
        // Names are read when `forbid_symbol` or `public_symbols` is set, and
        // `forbid_symbol` says which: with its names alike, `public_symbols` differs.
        let watched = *watched_symbols != other.watched_symbols;
        differ("forbid_symbol", watched);
        differ(
            "public_symbols",
            !watched && *uses_symbols != other.uses_symbols,
        );
        differ(
            "allow_implementers",
            *implementations != other.implementations,
        );
        keys
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TestsMode {
    Auto,
}

/// The component that `tests: auto` creates.
pub const TESTS: &str = "tests";

/// What a forbidding list covers: the names code uses (`forbid_symbol`) or the
/// external modules it imports (`forbid_external`). At the top level, an item
/// of either may let components or paths use it all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Forbid {
    Symbol,
    External,
}

impl Forbid {
    pub const ALL: [Forbid; 2] = [Forbid::Symbol, Forbid::External];

    /// The key of the list, at the top level and in a rule alike.
    pub fn key(self) -> &'static str {
        match self {
            Forbid::Symbol => "forbid_symbol",
            Forbid::External => "forbid_external",
        }
    }
}

/// A name in a rule's list, optionally with a reason of its own that is shown
/// instead of the reason of the whole rule.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Listed {
    Plain(String),
    Reasoned(Reasoned),
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reasoned {
    name: String,
    /// Why this item is listed; shown instead of the reason of the whole rule.
    #[serde(default)]
    because: Option<String>,
}

impl Listed {
    pub fn name(&self) -> &str {
        match self {
            Listed::Plain(name) | Listed::Reasoned(Reasoned { name, .. }) => name,
        }
    }

    pub fn because(&self) -> Option<&str> {
        match self {
            Listed::Plain(_) => None,
            Listed::Reasoned(Reasoned { because, .. }) => because.as_deref(),
        }
    }
}

/// An item of a `forbid_symbol` or `forbid_external` list: a plain name or module, or
/// one with a reason of its own and, at the top level, the components and paths that
/// may use it all the same.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ForbiddenName {
    Plain(String),
    Detailed(ForbiddenNameItem),
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForbiddenNameItem {
    name: String,
    /// Why this is forbidden; shown instead of the reason of the whole rule.
    #[serde(default)]
    because: Option<String>,
    /// Only at the top level: the components that may use it. Every other use is a
    /// violation, in the component that defines a forbidden name too. An item may be a
    /// glob over component names (`'api-*'`) or a set (`'@drivers'`).
    #[serde(default)]
    allow: Option<Vec<String>>,
    /// Only at the top level: globs of the paths whose files may use it, each a file or a
    /// directory relative to the root, as an `in` pattern, whatever component owns the
    /// file (test code and each instance of an isolated component too). A pattern that
    /// matches no file fails as unmatched.
    #[serde(default)]
    allow_in: Option<Vec<String>>,
}

impl ForbiddenName {
    pub fn name(&self) -> &str {
        match self {
            ForbiddenName::Plain(name)
            | ForbiddenName::Detailed(ForbiddenNameItem { name, .. }) => name,
        }
    }

    pub fn because(&self) -> Option<&str> {
        match self {
            ForbiddenName::Plain(_) => None,
            ForbiddenName::Detailed(item) => item.because.as_deref(),
        }
    }

    /// The components that may use the name, when the item lists them.
    pub fn allow(&self) -> Option<&[String]> {
        match self {
            ForbiddenName::Plain(_) => None,
            ForbiddenName::Detailed(item) => item.allow.as_deref(),
        }
    }

    /// The globs of the paths whose files may use the name, when the item lists them.
    pub fn allow_in(&self) -> Option<&[String]> {
        match self {
            ForbiddenName::Plain(_) => None,
            ForbiddenName::Detailed(item) => item.allow_in.as_deref(),
        }
    }

    /// Who may use the name all the same: the components, then the paths, as written.
    pub fn who_may(&self) -> Vec<String> {
        self.allow()
            .into_iter()
            .chain(self.allow_in())
            .flatten()
            .cloned()
            .collect()
    }

    /// Whether `component` may use the name although it is forbidden.
    pub fn allows(&self, component: &str) -> bool {
        self.allow()
            .is_some_and(|allowed| allowed.iter().any(|c| c == component))
    }
}

/// An entry of `accepted_gaps`: an evidence gap of one kind that the policy accepts, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AcceptedEntry {
    /// Source files no indexer covers that may stay that way.
    Uncovered {
        /// A glob or a list of globs of the files.
        files: Patterns,
        /// Why the files may stay uncovered, reported with the files it accepts.
        #[schemars(extend("minLength" = 1, "pattern" = "\\S"))]
        because: String,
    },
    /// Imports whose target is computed at run time (`import.meta.glob`, a `require()` or
    /// `import()` of a name built at run time), reviewed and accepted as they are. Every
    /// such import of `file` written as `specifier` is accepted; one unresolved for
    /// another cause is not.
    UnresolvedImports {
        /// The importing file, relative to the root, with no glob.
        file: String,
        /// The text of the import, as the report gives it in `places[].specifier`.
        #[schemars(extend("minLength" = 1))]
        specifier: String,
        /// Why the imports may stay unresolved, reported with the places it accepts.
        #[schemars(extend("minLength" = 1, "pattern" = "\\S"))]
        because: String,
    },
}

/// The kind of evidence gap an entry of `accepted_gaps` accepts, named as the
/// report names the gap's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptedKind {
    Uncovered,
    UnresolvedImports,
}

impl AcceptedKind {
    /// The kind as the policy writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            AcceptedKind::Uncovered => "uncovered",
            AcceptedKind::UnresolvedImports => "unresolved_imports",
        }
    }
}

impl AcceptedEntry {
    /// The kind of evidence gap it accepts.
    pub fn kind(&self) -> AcceptedKind {
        match self {
            AcceptedEntry::Uncovered { .. } => AcceptedKind::Uncovered,
            AcceptedEntry::UnresolvedImports { .. } => AcceptedKind::UnresolvedImports,
        }
    }

    /// Why the policy accepts the gap.
    pub fn because(&self) -> &str {
        match self {
            AcceptedEntry::Uncovered { because, .. }
            | AcceptedEntry::UnresolvedImports { because, .. } => because,
        }
    }

    /// The globs of the files an `uncovered` entry accepts; none for another kind.
    pub fn uncovered_patterns(&self) -> Vec<&str> {
        match self {
            AcceptedEntry::Uncovered { files, .. } => files.as_vec(),
            AcceptedEntry::UnresolvedImports { .. } => Vec::new(),
        }
    }

    /// The file and the specifier of the imports an `unresolved_imports` entry
    /// accepts; none for another kind.
    pub fn import(&self) -> Option<(&str, &str)> {
        match self {
            AcceptedEntry::UnresolvedImports {
                file, specifier, ..
            } => Some((file, specifier)),
            AcceptedEntry::Uncovered { .. } => None,
        }
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum NoCycles {
    #[default]
    Off,
    All(bool),
    Among(Vec<String>),
}

impl NoCycles {
    pub fn covers(&self, component: &str) -> bool {
        match self {
            NoCycles::Off => false,
            NoCycles::All(on) => *on,
            NoCycles::Among(list) => list.iter().any(|c| c == component),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// A glob or a list of globs naming a module: a directory or a file. A named placeholder
    /// such as <feature> matches one directory like *, and both ends of an import that name
    /// it must fill it the same way.
    #[serde(rename = "in")]
    pub patterns: Patterns,
    /// When set, other components may import only these paths.
    #[serde(default)]
    pub public: Option<Patterns>,
    /// Why the public surface or the importer list exists; shown with their violations.
    #[serde(default)]
    pub because: Option<String>,
    /// Files matching these patterns do not belong to this component, even though `in`
    /// matches them.
    #[serde(default)]
    pub except: Option<Patterns>,
    /// Which component wins when several match a file: the higher priority, then the longer
    /// pattern. Default 0.
    #[serde(default)]
    pub priority: i32,
    /// The directories matched by `in` (each pattern needs a `*`, no `**`) are instances that
    /// must not import each other.
    #[serde(default)]
    pub isolated: bool,
    /// When set, other components may use only these names from this component's packages.
    /// In a language whose uses of names easement does not read, the report has a `symbols`
    /// evidence gap instead.
    #[serde(default)]
    pub public_symbols: Option<Vec<String>>,
    /// When set, only these components (and the component itself) may import it. An item
    /// may be a glob over component names (`'api-*'`) or a set (`'@drivers'`).
    #[serde(default)]
    pub allow_importers: Option<Vec<String>>,
    /// Named surfaces: paths of the component open only to the components each lists. With
    /// surfaces and no `public`, the public surface is empty.
    #[serde(default)]
    pub surfaces: BTreeMap<String, Surface>,
    /// The component may match no file. Otherwise an `in` pattern that matches no file of the
    /// project fails as `unmatched`. Default false.
    #[serde(default)]
    pub optional: bool,
    /// Who to ask about the component and its rules: a team or a person. Printed with the
    /// violations of the component.
    #[serde(default)]
    pub owner: Option<String>,
    /// Globs of type names that belong in this component (*Repository): a class, struct,
    /// interface or trait so named that another component defines fails as naming. Types are
    /// read from the index; files no index reads are an evidence gap.
    #[serde(default)]
    pub defines: Vec<String>,
    /// With `packages`, the part of the files `in` matches that the component owns, as the
    /// language or manifest names it: `feature/fake` for the Cargo feature `fake`. The file
    /// itself stays with the component that has no `part`.
    #[serde(default)]
    pub part: Option<String>,
}

impl Component {
    /// The paths of the public surface, when the component restricts it:
    /// `public`, or none when it declares only named `surfaces`.
    pub fn public_surface(&self) -> Option<Vec<&str>> {
        match &self.public {
            Some(public) => Some(public.as_vec()),
            None if !self.surfaces.is_empty() => Some(Vec::new()),
            None => None,
        }
    }
}

/// A named surface: paths of a component that only the listed components may import.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// A glob or a list of globs inside the component, naming a module as `public` does.
    #[serde(rename = "in")]
    pub patterns: Patterns,
    /// The components that may import these paths; each must be in `allow_importers` when the
    /// component has one. An item may be a glob over component names (`'api-*'`) or a set
    /// (`'@drivers'`).
    #[schemars(length(min = 1))]
    pub importers: Vec<String>,
    /// Why the surface exists; shown with its violations.
    #[serde(default)]
    pub because: Option<String>,
}

/// One layer of `layers`: a component, sibling components that do not
/// depend on each other, or a closed component that the layers above it
/// cannot reach past.
#[derive(Debug, JsonSchema)]
#[schemars(untagged)]
pub enum Layer {
    One(String),
    Siblings(#[schemars(length(min = 2))] Vec<String>),
    Named(NamedLayer),
}

impl<'de> Deserialize<'de> for Layer {
    /// By the shape of the value, so a mistyped key of a named layer
    /// (`close:`) is named in the error, not lost in "no variant matched".
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match Value::deserialize(deserializer)? {
            Value::String(name) => Ok(Layer::One(name)),
            seq @ Value::Sequence(_) => serde_norway::from_value(seq)
                .map(Layer::Siblings)
                .map_err(|e| D::Error::custom(format!("a list of sibling layers: {e}"))),
            map @ Value::Mapping(_) => serde_norway::from_value(map)
                .map(Layer::Named)
                .map_err(|e| D::Error::custom(format!("a layer {{ name, closed }}: {e}"))),
            _ => Err(D::Error::custom(
                "a layer is a component name, a list of siblings or { name, closed }",
            )),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedLayer {
    name: String,
    /// The layers above may not reach past this one.
    #[serde(default)]
    closed: bool,
}

impl Layer {
    pub fn names(&self) -> Vec<&str> {
        match self {
            Layer::One(name) | Layer::Named(NamedLayer { name, .. }) => vec![name],
            Layer::Siblings(names) => names.iter().map(String::as_str).collect(),
        }
    }

    /// Whether the layers above may not reach past it.
    pub fn closed(&self) -> bool {
        matches!(self, Layer::Named(NamedLayer { closed: true, .. }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Patterns {
    One(String),
    Many(#[schemars(length(min = 1))] Vec<String>),
}

impl Patterns {
    pub fn as_vec(&self) -> Vec<&str> {
        match self {
            Patterns::One(p) => vec![p.as_str()],
            Patterns::Many(ps) => ps.iter().map(String::as_str).collect(),
        }
    }
}

/// What a chain of `must_not_reach` follows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    #[default]
    Files,
    Symbols,
}

impl Reach {
    /// The value as the policy writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Reach::Files => "files",
            Reach::Symbols => "symbols",
        }
    }
}

#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Components this one may depend on. An item may carry its own reason, shown by
    /// `explain`, and may be a glob over component names (`'api-*'`) or a set (`'@drivers'`).
    #[serde(default)]
    pub may_depend_on: Vec<Listed>,
    /// Components that are never allowed, even if common or layers would allow them. An item
    /// may carry its own reason, and may be a glob or a set.
    #[serde(default)]
    pub must_not_depend_on: Vec<Listed>,
    /// Components this component must not depend on, directly or through any chain of
    /// imports, even when every hop is allowed. An item may carry its own reason, and may be
    /// a glob or a set.
    #[serde(default)]
    pub must_not_reach: Vec<Listed>,
    /// External modules this component may use; unset means no restriction. A pattern covers
    /// submodules: lodash covers lodash/fp. $std stands for the standard library of the
    /// importing file's language. An item may carry its own reason.
    #[serde(default)]
    pub may_use_external: Option<Vec<Listed>>,
    /// External modules this component must not use, besides those the top-level
    /// `forbid_external` forbids. $std stands for the standard library of the importing
    /// file's language. An item may carry its own reason.
    #[serde(default)]
    // Read with `allow` so that loading refuses it by name; editors are not offered it.
    #[schemars(with = "Vec<Listed>")]
    pub forbid_external: Vec<ForbiddenName>,
    /// Names this component must not use, as `module.Name`: the module by its path or by
    /// the end of it, cut where its language cuts module names (`ent.Client`,
    /// `client::Client`), a member after its type (`ent.Client.Query`). In a language whose uses
    /// of names easement does not read, the report has a `symbols` evidence gap instead. An
    /// item may carry its own reason.
    #[serde(default)]
    // Read with `allow` so that loading refuses it by name; editors are not offered it.
    #[schemars(with = "Vec<Listed>")]
    pub forbid_symbol: Vec<ForbiddenName>,
    /// Components that every directory of this component must import at least once. An item
    /// may carry its own reason, and may be a glob or a set: each component it covers is
    /// required.
    #[serde(default)]
    pub must_depend_on: Vec<Listed>,
    /// External modules that every directory of this component must use; a pattern covers
    /// submodules. An item may carry its own reason.
    #[serde(default)]
    pub must_use_external: Vec<Listed>,
    /// File names or globs that every directory of this component must contain. An item may
    /// carry its own reason.
    #[serde(default)]
    pub requires_file: Vec<Listed>,
    /// File names or globs that no file of this component may match. An item may carry its
    /// own reason.
    #[serde(default)]
    pub forbid_file: Vec<Listed>,
    /// Regular expressions that some file in every directory of this component must match,
    /// for dependencies written as comments (`//go:embed`, `goverter:converter`). An item may
    /// carry its own reason.
    #[serde(default)]
    pub requires_directive: Vec<Listed>,
    /// When set, only these components (and the component itself) may hold a type
    /// that implements or extends a type of this component, directly or through its
    /// ancestors; `[]` leaves only the component itself. Read from the relations an
    /// index declares, which is no dependency: a language without them is an
    /// evidence gap. An item may be a glob over component names (`'api-*'`) or a
    /// set (`'@drivers'`).
    #[serde(default)]
    pub allow_implementers: Option<Vec<String>>,
    /// Most components this one may depend on.
    #[serde(default)]
    pub max_fan_out: Option<usize>,
    /// Highest instability, out / (in + out), from 0 (stable) to 1.
    #[serde(default)]
    pub max_instability: Option<f64>,
    /// Why the rule exists; shown with its violations.
    #[serde(default)]
    pub because: Option<String>,
}

impl Rule {
    /// The list of the rule that `forbid` keys.
    pub fn own_forbidden(&self, forbid: Forbid) -> &[ForbiddenName] {
        match forbid {
            Forbid::Symbol => &self.forbid_symbol,
            Forbid::External => &self.forbid_external,
        }
    }
}

impl Config {
    /// The top-level list that `forbid` keys.
    pub fn top_forbidden(&self, forbid: Forbid) -> &[ForbiddenName] {
        match forbid {
            Forbid::Symbol => &self.forbid_symbol,
            Forbid::External => &self.forbid_external,
        }
    }

    /// The config of a value merged from the configuration at `path` and the
    /// files it extends (`policy::Policy::load`); `path` names it in errors.
    pub fn from_merged(value: Value, path: &Path) -> Result<Self> {
        if value.get("uncovered_ok").is_some() {
            bail!(
                "invalid config {}: `uncovered_ok` is replaced by `accepted_gaps`; write each entry as `{{ kind: uncovered, files: <globs>, because: <why> }}`",
                path.display()
            );
        }
        // The merged value has no line numbers, so the error names the path to the field.
        let config: Config = serde_path_to_error::deserialize(value)
            .with_context(|| format!("invalid config {}", path.display()))?;
        config.checked()
    }

    /// The config as rules read it: with the `tests` component of `tests: auto`, its
    /// globs and sets expanded, and every key checked against the others.
    fn checked(self) -> Result<Self> {
        let config = self.with_tests()?;
        config.check_written()?;
        let config = config.expand()?;
        config.validate()?;
        Ok(config)
    }

    /// Fails when `name` is no component, naming the one it is likely a typo of.
    pub fn require_component(&self, name: &str) -> Result<()> {
        if self.components.contains_key(name) {
            return Ok(());
        }
        Err(unknown_component(
            name,
            "",
            self.components.keys().map(String::as_str),
        ))
    }

    /// The scan-relevant part of the policy: everything the scan reads. Two
    /// policies with an equal part can be judged on one graph.
    pub fn scan_policy(&self) -> ScanPolicy {
        ScanPolicy {
            exclude: self.exclude.clone(),
            target_only: self.target_only.clone(),
            indexers: self.indexers.clone(),
            reach: self.reach,
            packages: self.packages,
            tests: self.tests.is_some(),
            uses_symbols: self.uses_symbols(),
            watched_symbols: self.forbidden_symbol_names(),
            implementations: self
                .rules
                .values()
                .any(|rule| rule.allow_implementers.is_some()),
        }
    }

    /// Whether any rule needs the uses of names, not only the imports.
    fn uses_symbols(&self) -> bool {
        self.components.values().any(|c| c.public_symbols.is_some())
            || !self.forbid_symbol.is_empty()
            || self.rules.values().any(|r| !r.forbid_symbol.is_empty())
    }

    /// The names that `forbid_symbol` lists, without the qualifier: `locale` of `I18n.locale`.
    fn forbidden_symbol_names(&self) -> BTreeSet<String> {
        self.forbid_symbol
            .iter()
            .chain(
                self.rules
                    .values()
                    .flat_map(|rule| rule.forbid_symbol.iter()),
            )
            .filter_map(|listed| listed.name().rsplit_once('.'))
            .map(|(_, name)| name.to_string())
            .collect()
    }

    /// Adds the `tests` component when `tests: auto` asks for it.
    fn with_tests(mut self) -> Result<Self> {
        if self.tests.is_none() {
            return Ok(self);
        }
        if self.components.contains_key(TESTS) {
            bail!("`tests: auto` creates a component named `{TESTS}`, which is already declared");
        }
        self.components.insert(
            TESTS.to_string(),
            Component {
                patterns: Patterns::Many(
                    registry::test_patterns()
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                ),
                public: None,
                because: None,
                except: Some(Patterns::Many(
                    registry::not_test_patterns()
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                )),
                priority: 1_000_000,
                isolated: false,
                public_symbols: None,
                allow_importers: None,
                surfaces: BTreeMap::new(),
                // A project may have no tests yet.
                optional: true,
                owner: None,
                defines: Vec::new(),
                part: None,
            },
        );
        Ok(self)
    }

    /// The owner of each component that names one.
    pub fn owners(&self) -> std::collections::BTreeMap<String, String> {
        self.components
            .iter()
            .filter_map(|(name, c)| Some((name.clone(), c.owner.clone()?)))
            .collect()
    }

    /// Whether violations of `rule` are warnings rather than failures.
    /// The baseline file, relative to the root.
    pub fn baseline_file(&self) -> PathBuf {
        self.baseline
            .clone()
            .unwrap_or_else(|| DEFAULT_BASELINE.into())
    }

    pub fn warns(&self, rule: RuleId) -> bool {
        self.warn.iter().any(|w| w == rule.as_str())
    }

    pub fn reason(&self, from: &str) -> Option<&str> {
        self.rules.get(from).and_then(|r| r.because.as_deref())
    }

    pub fn forbids(&self, from: &str, to: &str) -> bool {
        self.rules.get(from).is_some_and(|r| {
            r.must_not_depend_on
                .iter()
                .chain(&r.must_not_reach)
                .any(|c| c.name() == to)
        })
    }

    /// Whether `must_not_reach` of `from` names `to`: not even a chain of
    /// imports through other components may reach it.
    pub fn forbids_reach(&self, from: &str, to: &str) -> bool {
        self.rules
            .get(from)
            .is_some_and(|r| r.must_not_reach.iter().any(|c| c.name() == to))
    }

    /// The reason given with `to` in the `must_not_depend_on` or
    /// `must_not_reach` of `from`, if any.
    pub fn forbid_reason(&self, from: &str, to: &str) -> Option<&str> {
        let rule = self.rules.get(from)?;
        rule.must_not_depend_on
            .iter()
            .chain(&rule.must_not_reach)
            .find(|c| c.name() == to)?
            .because()
    }

    /// The reason given with `to` in the `may_depend_on` of `from`, if any.
    pub fn allow_reason(&self, from: &str, to: &str) -> Option<&str> {
        self.rules
            .get(from)?
            .may_depend_on
            .iter()
            .find(|c| c.name() == to)?
            .because()
    }

    /// What lets `from` depend on `to`, when something does and nothing
    /// forbids it.
    pub fn grant(&self, from: &str, to: &str) -> Option<Grant> {
        if from == to {
            return Some(Grant::SameComponent);
        }
        if self.forbids(from, to) {
            return None;
        }
        if self.tests.is_some() && from == TESTS && !self.rules.contains_key(TESTS) {
            Some(Grant::Tests)
        } else if self
            .rules
            .get(from)
            .is_some_and(|r| r.may_depend_on.iter().any(|c| c.name() == to))
        {
            Some(Grant::MayDependOn)
        } else if self.common.iter().any(|c| c == to) {
            Some(Grant::Common)
        } else if self.above(from, to) {
            Some(Grant::Layers)
        } else {
            None
        }
    }

    /// Why `layers` keep `from` off `to` although both are layers, if they do:
    /// they are siblings, or a closed layer lies between them.
    pub fn layer_block(&self, from: &str, to: &str) -> Option<String> {
        let at = |name: &str| self.layers.iter().position(|l| l.names().contains(&name));
        let (f, t) = (at(from)?, at(to)?);
        if f == t && from != to {
            return Some("they are siblings in one layer".to_string());
        }
        let closed = self.layers.get(f + 1..t)?.iter().find(|l| l.closed())?;
        Some(format!(
            "the closed layer {} is between them",
            closed.names().join(", ")
        ))
    }

    /// Whether `from` is a higher layer than `to`, with no closed layer between.
    fn above(&self, from: &str, to: &str) -> bool {
        let at = |name: &str| self.layers.iter().position(|l| l.names().contains(&name));
        // A closed layer between them stops the layers above from reaching past it.
        matches!((at(from), at(to)), (Some(f), Some(t))
            if f < t && !self.layers[f + 1..t].iter().any(Layer::closed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_relevant_parts_of_two_policies_name_the_keys_they_differ_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("easement.yml");
        let scan = |text: &str| {
            std::fs::write(&path, text).unwrap();
            load(&path).unwrap().scan_policy()
        };
        let base = scan("version: 1\ncomponents:\n  a: { in: a }\nexclude: [gen]\n");
        let same = scan(
            "version: 1\ncomponents:\n  a: { in: a, owner: x }\nexclude: [gen]\nstrict: true\n",
        );
        assert!(base.differences(&same).is_empty());
        let head = scan(
            "version: 1\ncomponents:\n  a: { in: a }\nexclude: [gen, vendor]\ntests: auto\nforbid_symbol: [\"d.T\"]\n",
        );
        assert_eq!(
            base.differences(&head),
            ["exclude", "tests", "forbid_symbol"]
        );
        // The declarations an index gives no relations are read only for
        // `allow_implementers`, whatever it lists.
        let limited = scan(
            "version: 1\ncomponents:\n  a: { in: a }\nexclude: [gen]\nrules:\n  a: { allow_implementers: [] }\n",
        );
        assert_eq!(base.differences(&limited), ["allow_implementers"]);
        let listed = scan(
            "version: 1\ncomponents:\n  a: { in: a }\n  b: { in: b }\nexclude: [gen]\nrules:\n  a: { allow_implementers: [b] }\n",
        );
        assert!(limited.differences(&listed).is_empty());
    }

    #[test]
    fn a_top_level_forbid_symbol_counts_as_a_use_of_names_and_must_name_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("easement.yml");
        std::fs::write(
            &path,
            "version: 1
components:
  a: { in: a }
forbid_symbol: [\"d.T\"]
",
        )
        .unwrap();
        let scan = load(&path).unwrap().scan_policy();
        assert!(scan.uses_symbols);
        assert!(scan.watched_symbols.contains("T"));
        std::fs::write(
            &path,
            "version: 1
components:
  a: { in: a }
forbid_symbol: [T]
",
        )
        .unwrap();
        let error = format!("{:#}", load(&path).unwrap_err());
        assert!(error.contains("must look like `package.Name`"), "{error}");
    }

    #[test]
    fn merge_keys_share_a_part_of_several_rules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("easement.yml");
        std::fs::write(
            &path,
            "version: 1
components:
  a: { in: a }
  b: { in: b }
  c: { in: c }
x-forbidden: &forbidden
  forbid_symbol:
    - { name: \"d.T\", because: no raw clients }
rules:
  a: { <<: *forbidden, may_depend_on: [b] }
  b: { <<: *forbidden }
",
        )
        .unwrap();
        let c = load(&path).unwrap();
        assert_eq!(c.rules["a"].forbid_symbol.len(), 1);
        assert_eq!(c.rules["b"].forbid_symbol[0].name(), "d.T");
        assert_eq!(c.rules["a"].may_depend_on.len(), 1);
        assert!(c.rules["b"].may_depend_on.is_empty());

        // Only keys that start with `x-` are free; a typo is still an error.
        std::fs::write(
            &path,
            "version: 1\ncomponents:\n  a: { in: a }\nforbidden: {}\n",
        )
        .unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn a_config_error_names_the_path_to_the_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("easement.yml");
        std::fs::write(
            &path,
            "version: 1\ncomponents:\n  a: { in: a }\n  b: { in: b, publik: [x] }\n",
        )
        .unwrap();
        let err = format!("{:#}", load(&path).unwrap_err());
        assert!(
            err.contains("components.b.publik: unknown field `publik`"),
            "{err}"
        );
    }

    fn load(path: &Path) -> Result<Config> {
        Ok(crate::policy::Policy::load(path, None)?.config)
    }

    fn parse(yaml: &str) -> Result<Config> {
        serde_norway::from_str::<Config>(yaml)?.checked()
    }

    #[test]
    fn allows_self_common_and_declared() {
        let c = parse(
            "version: 1
components:
  a: { in: a }
  b: { in: b }
  c: { in: c }
  m: { in: m }
common: [m]
rules:
  a: { may_depend_on: [b] }
",
        )
        .unwrap();
        assert!(c.grant("a", "a").is_some());
        assert!(c.grant("a", "b").is_some());
        assert!(c.grant("c", "m").is_some());
        assert!(!c.grant("a", "c").is_some());
        assert!(!c.grant("b", "a").is_some());
    }

    #[test]
    fn sibling_layers_are_independent_and_a_closed_layer_cannot_be_skipped() {
        let c = parse(
            "version: 1
components:
  web: { in: web }
  api: { in: api }
  jobs: { in: jobs }
  service: { in: service }
  repo: { in: repo }
layers:
  - web
  - [api, jobs]
  - { name: service, closed: true }
  - repo
",
        )
        .unwrap();
        assert!(c.grant("web", "api").is_some());
        assert!(!c.grant("api", "jobs").is_some());
        assert!(!c.grant("jobs", "api").is_some());
        assert!(c.grant("api", "service").is_some());
        assert!(c.grant("service", "repo").is_some());
        // Nothing above `service` reaches past it.
        assert!(!c.grant("api", "repo").is_some());
        assert!(!c.grant("web", "repo").is_some());
        assert!(!c.grant("repo", "web").is_some());
        assert_eq!(
            c.layer_block("api", "repo").as_deref(),
            Some("the closed layer service is between them")
        );
        assert_eq!(
            c.layer_block("api", "jobs").as_deref(),
            Some("they are siblings in one layer")
        );
        assert_eq!(c.layer_block("service", "repo"), None);
        let typo = "version: 1\ncomponents:\n  a: { in: a }\nlayers: [{ name: a, close: true }]\n";
        assert!(format!("{:#}", parse(typo).unwrap_err()).contains("unknown field `close`"));
        let lone = "version: 1\ncomponents:\n  a: { in: a }\nlayers: [[a]]\n";
        assert!(format!("{:#}", parse(lone).unwrap_err()).contains("fewer than two siblings"));
        let twice =
            "version: 1\ncomponents:\n  a: { in: a }\n  b: { in: b }\nlayers: [a, [a, b]]\n";
        assert!(format!("{:#}", parse(twice).unwrap_err()).contains("twice"));
    }

    #[test]
    fn layers_allow_downwards_and_forbidden_wins() {
        let c = parse(
            "version: 1
components:
  top: { in: top }
  mid: { in: mid }
  low: { in: low }
  m: { in: m }
common: [m]
layers: [top, mid, low]
rules:
  top: { must_not_depend_on: [low, m] }
",
        )
        .unwrap();
        assert!(c.grant("top", "mid").is_some());
        assert!(c.grant("mid", "low").is_some());
        assert!(!c.grant("mid", "top").is_some());
        assert!(!c.grant("low", "mid").is_some());
        assert!(!c.grant("top", "low").is_some());
        assert!(!c.grant("top", "m").is_some());
        assert!(c.grant("mid", "m").is_some());
    }

    #[test]
    fn listed_names_carry_their_own_reason() {
        let c = parse(
            "version: 1
components:
  a: { in: a }
  b: { in: b }
  c: { in: c }
rules:
  a:
    must_not_depend_on: [{ name: b, because: why b }, c]
    because: why a
",
        )
        .unwrap();
        assert!(c.forbids("a", "b") && c.forbids("a", "c"));
        assert_eq!(c.forbid_reason("a", "b"), Some("why b"));
        assert_eq!(c.forbid_reason("a", "c"), None);
        assert!(
            parse(
                "version: 1
components:
  a: { in: a }
rules:
  a: { forbid_external: [{ name: x, because: y, oops: z }] }
"
            )
            .is_err()
        );
    }

    /// An example names one target, and only a rule that can reject that kind
    /// of target, only when it expects a rejection.
    #[test]
    fn tests_auto_adds_a_component_that_is_open_unless_ruled() {
        let open = parse(
            "version: 1
components:
  a: { in: a }
tests: auto
",
        )
        .unwrap();
        assert!(open.components.contains_key("tests"));
        assert!(open.grant("tests", "a").is_some());
        assert!(!open.grant("a", "tests").is_some());
        let ruled = parse(
            "version: 1
components:
  a: { in: a }
  helper: { in: testhelper }
tests: auto
rules:
  tests: { may_depend_on: [helper] }
",
        )
        .unwrap();
        assert!(ruled.grant("tests", "helper").is_some());
        assert!(!ruled.grant("tests", "a").is_some());
        let err = parse(
            "version: 1
components:
  tests: { in: t }
tests: auto
",
        )
        .unwrap_err();
        assert!(err.to_string().contains("already declared"));
    }

    #[test]
    fn an_accepted_gap_names_its_kind_and_needs_a_reason() {
        let with = |entry: &str| {
            parse(&format!(
                "version: 1\ncomponents:\n  a: {{ in: a }}\naccepted_gaps:\n  - {entry}\n"
            ))
        };
        let c = with("{ kind: uncovered, files: [tools/**, gen/x.go], because: build helpers }")
            .unwrap();
        assert_eq!(c.accepted_gaps[0].kind(), AcceptedKind::Uncovered);
        assert_eq!(c.accepted_gaps[0].because(), "build helpers");
        assert_eq!(
            c.accepted_gaps[0].uncovered_patterns(),
            ["tools/**", "gen/x.go"]
        );
        let error = |entry: &str| format!("{:#}", with(entry).unwrap_err());
        assert!(
            error("{ kind: uncovered, files: tools/** }").contains("missing field `because`"),
            "{}",
            error("{ kind: uncovered, files: tools/** }")
        );
        assert!(error("{ kind: uncovered, files: tools/**, because: ' ' }").contains("empty"));
        assert!(error("{ files: tools/**, because: x }").contains("missing field `kind`"));
        let imports = with(
            "{ kind: unresolved_imports, file: src/i18n.ts, specifier: './locales/*.json', because: by language }",
        )
        .unwrap();
        assert_eq!(
            imports.accepted_gaps[0].kind(),
            AcceptedKind::UnresolvedImports
        );
        assert_eq!(
            imports.accepted_gaps[0].import(),
            Some(("src/i18n.ts", "./locales/*.json"))
        );
        // A Next.js route is a path, not a glob.
        let route = with(
            "{ kind: unresolved_imports, file: 'src/app/[locale]/layout.tsx', specifier: x, because: y }",
        );
        assert!(route.is_ok(), "{route:?}");
        for file in [
            "src/*.ts",
            "/src/i18n.ts",
            "./src/i18n.ts",
            "../i18n.ts",
            "''",
        ] {
            let said = error(&format!(
                "{{ kind: unresolved_imports, file: {file}, specifier: x, because: y }}"
            ));
            assert!(
                said.contains("relative to the root, with no glob"),
                "{file}: {said}"
            );
        }
        assert!(
            error("{ kind: unresolved_imports, file: a.ts, specifier: '', because: y }")
                .contains("empty `specifier`")
        );
        assert!(
            error("{ kind: unresolved_imports, file: a.ts, because: y }")
                .contains("missing field `specifier`")
        );
        // A gap that is a fault of the tool or the environment is no decision about
        // the code, so it cannot be accepted.
        let fault = error("{ kind: unknown_scheme, files: tools/**, because: x }");
        assert!(
            fault.contains("unknown variant `unknown_scheme`"),
            "{fault}"
        );
        // Ways past the bound are a limit of easement (ADR-0011).
        let limit = error("{ kind: unlisted_ways, files: src/**, because: x }");
        assert!(limit.contains("unknown variant `unlisted_ways`"), "{limit}");
        assert!(
            error("{ kind: uncoverd, files: tools/**, because: x }").contains("unknown variant")
        );
        assert!(
            error("{ kind: uncovered, files: tools/**, because: x, name: y }")
                .contains("unknown field `name`")
        );
        assert!(error("{ kind: uncovered, files: [], because: x }").contains("lists no file"));
        assert!(error("{ kind: uncovered, files: 'a/<x>', because: x }").contains("placeholder"));
    }

    #[test]
    fn uncovered_ok_fails_to_load_and_names_accepted_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("easement.yml");
        std::fs::write(
            &path,
            "version: 1\ncomponents:\n  a: { in: a }\nuncovered_ok: [tools/**]\n",
        )
        .unwrap();
        let error = format!("{:#}", load(&path).unwrap_err());
        assert!(
            error.contains("`uncovered_ok` is replaced by `accepted_gaps`"),
            "{error}"
        );
    }

    #[test]
    fn may_depend_on_carries_reasons() {
        let c = parse(
            "version: 1
components:
  a: { in: a }
  b: { in: b }
rules:
  a: { may_depend_on: [{ name: b, because: why b }] }
",
        )
        .unwrap();
        assert!(c.grant("a", "b").is_some());
        assert_eq!(c.allow_reason("a", "b"), Some("why b"));
    }
}
