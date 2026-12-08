//! A project as a run opens it: its policy, the scan of its files, what the
//! policy judges of the scan, and the analysis every command reads.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::components::ComponentMap;
use crate::config::Config;
use crate::policy::Policy;
use crate::{
    chains, check, diagram, examples, implementations, indexer, lang, manifests, matching, relpath,
    report, scan, suppress, symbols, unused,
};

pub struct Project {
    pub root: PathBuf,
    pub policy: Policy,
    /// The config file, resolved.
    pub config_path: PathBuf,
}

impl Project {
    pub fn open(config_path: &Path) -> Result<Self> {
        let policy = Policy::load(config_path, None)?;
        let config_path = dunce::canonicalize(config_path)
            .with_context(|| format!("cannot resolve {}", config_path.display()))?;
        let root = config_path
            .parent()
            .context("config has no parent directory")?
            .to_path_buf();
        Ok(Self {
            root,
            policy,
            config_path,
        })
    }

    /// The config of the policy the project was opened with.
    pub fn config(&self) -> &Config {
        &self.policy.config
    }

    /// The config file, relative to the root with `/` separators, as violations name it.
    pub fn config_file(&self) -> Result<String> {
        Ok(relpath::slash(self.config_path.strip_prefix(&self.root)?))
    }

    pub fn baseline_path(&self) -> PathBuf {
        self.root.join(self.config().baseline_file())
    }

    pub fn analyze(&self, cache: &mut scan::Cache) -> Result<Analysis> {
        let scan = self.scan(cache)?;
        self.analysis(scan)
    }

    /// As [`Project::analyze`], with the flow of the index whatever `reach` says.
    pub fn analyze_with_flow(&self, cache: &mut scan::Cache) -> Result<Analysis> {
        let scan = scan::scan_with_flow(&self.root, &self.config().scan_policy(), cache)?;
        self.analysis(scan)
    }

    /// The project as the policy it was opened with scans it.
    pub fn scan(&self, cache: &mut scan::Cache) -> Result<scan::Scan> {
        scan::scan(&self.root, &self.config().scan_policy(), cache)
    }

    /// What `policy` says of the scanned code: its violations, and what its
    /// rules could not judge. Any policy with the scan-relevant part of the
    /// project's can be judged on its scan.
    pub fn judge(&self, policy: &Policy, scan: &scan::Scan) -> Result<Judgment> {
        self.judgment(policy, scan, true)
    }

    /// As [`Project::judge`], but a diagram that cannot be read leaves the
    /// `diagram` rule unjudged, and says why in `unread_diagram`, instead of
    /// failing: for a command that tells it itself, as `review` does.
    pub fn judge_despite_unread_diagram(
        &self,
        policy: &Policy,
        scan: &scan::Scan,
    ) -> Result<Judgment> {
        self.judgment(policy, scan, false)
    }

    fn judgment(
        &self,
        policy: &Policy,
        scan: &scan::Scan,
        unread_diagram_fails: bool,
    ) -> Result<Judgment> {
        let config = &policy.config;
        let map = ComponentMap::new(config)?;
        symbols::contradicted_grants(config, &map, &scan.all_files, &scan.symbols)?;
        let (mut violations, component_deps, mut stats) = check::evaluate(config, &map, &scan.deps);
        violations.extend(symbols::symbols(config, &map, &scan.symbols));
        violations.extend(check::naming(config, &map, &scan.types)?);
        violations.extend(implementations::violations(
            config,
            &map,
            &scan.implementations,
        ));
        let undeclared =
            manifests::undeclared(config, &map, &self.root, &scan.deps, &scan.all_files);
        violations.extend(undeclared.violations);
        let suppress::Applied {
            kept: mut violations,
            mut honoured,
        } = suppress::apply(violations, &scan.suppressions);
        let config_file = self.config_file()?;
        violations.extend(matching::unmatched(
            policy,
            &map,
            &scan.all_files,
            &scan.deps,
            &config_file,
        ));
        let unread = scan.unread_sources();
        violations.extend(matching::unmatched_accepted(
            policy,
            &map,
            &unread,
            &scan.cannot_run(),
            &config_file,
        ));
        violations.extend(matching::unmatched_imports(
            policy,
            &as_matched(&scan.unresolved_imports),
            &unread,
            &config_file,
        ));
        violations.extend(symbols::unmatched_symbols(
            policy,
            &scan.known_symbols,
            scan.indexed_whole(),
            &config_file,
        ));
        violations.extend(examples::check(policy, &map, &self.root));
        violations.extend(chains::cycles(config, &component_deps));
        let mut unread_diagram = None;
        match diagram::check(policy, &component_deps) {
            Ok(drawn) => violations.extend(drawn),
            Err(err) if unread_diagram_fails => return Err(err),
            Err(err) => unread_diagram = Some(format!("{err:#}")),
        }
        violations.extend(chains::reaches(
            config,
            &map,
            &scan.deps,
            &scan.all_files,
            scan.reach_flow(config),
        ));
        violations.extend(check::metrics(config, &component_deps));
        violations.extend(matching::orphans(config, &map, &scan.paths));
        violations.extend(check::forbidden_files(config, &map, &scan.all_files));
        violations.extend(check::required(
            &self.root,
            config,
            &map,
            &scan.deps,
            &scan.paths,
            &scan.all_files,
        ));
        let unused = unused::unused(&unused::Input {
            config,
            map: &map,
            root: &self.root,
            deps: &scan.deps,
            unread_deps: &scan.unread_deps,
            unread: &scan.unread,
            paths: &scan.paths,
            all_files: &scan.all_files,
            uncovered: &scan.uncovered,
            unresolved: &scan.unresolved_imports,
            unread_unresolved: &scan.unread_unresolved_imports,
        })?;
        violations.extend(unused.violations);
        chains::attribute(policy, &map, &scan.deps, &mut violations);
        for suppression in &mut honoured {
            chains::attribute(policy, &map, &scan.deps, &mut suppression.excused);
        }
        stats.unused_gaps = unused.reasons;
        stats.frameworks = unused.frameworks;
        stats.manifests_gaps = undeclared.reasons;
        Ok(Judgment {
            violations,
            suppressions: honoured,
            component_deps,
            stats,
            map,
            unread_diagram,
        })
    }

    /// The analysis of a scan under the policy the project was opened with,
    /// over the whole project: what a run reports on narrows its violations
    /// afterwards, never what was read, so every evidence gap counts.
    pub fn analysis(&self, scan: scan::Scan) -> Result<Analysis> {
        let judgment = self.judge(&self.policy, &scan)?;
        self.analysis_of(judgment, scan)
    }

    /// As [`Project::analysis`], but a diagram that cannot be read leaves the
    /// `diagram` rule unjudged, as [`Project::judge_despite_unread_diagram`] does.
    pub fn analysis_despite_unread_diagram(&self, scan: scan::Scan) -> Result<Analysis> {
        let judgment = self.judge_despite_unread_diagram(&self.policy, &scan)?;
        self.analysis_of(judgment, scan)
    }

    /// The analysis of a scan from the judgment of the project's own policy on it.
    fn analysis_of(&self, judgment: Judgment, scan: scan::Scan) -> Result<Analysis> {
        let Judgment {
            violations,
            suppressions,
            component_deps,
            mut stats,
            map,
            unread_diagram,
        } = judgment;
        if self
            .config()
            .components
            .values()
            .any(|c| !c.defines.is_empty())
        {
            let unseen: std::collections::BTreeSet<String> = scan
                .paths
                .iter()
                .filter(|f| map.component_of(f).is_some())
                // Types come from an index; an adapter reads imports alone.
                .filter(|f| !indexer::indexed(f))
                .map(|f| relpath::extension(f))
                .filter(|ext| !ext.is_empty())
                .map(str::to_string)
                .collect();
            stats.naming_unseen = unseen.into_iter().collect();
        }
        if self.config().packages {
            stats.packages_gaps = scan.packages_problems.clone();
        }
        stats.declarations_gaps = scan.declarations_problems.clone();
        stats.unlisted_ways_gaps = unlisted_ways(&map, &scan.deps);
        stats.schemes_gaps = scan.unknown_schemes.clone();
        let paths: Vec<&str> = scan.paths.iter().map(String::as_str).collect();
        stats.symbols_gaps = symbols::symbols_unverified(
            self.config(),
            &map,
            &paths,
            &scan.deps,
            &scan.unverified_symbols,
        );
        stats.implementations_gaps = implementations::gaps(
            self.config(),
            &map,
            &implementations::Scanned {
                files: &scan.paths,
                deps: &scan.deps,
                types: &scan.types,
                unrelated: &scan.unrelated,
            },
        );
        stats.files = scan.paths.len();
        (stats.indexed, stats.from_cache) = (scan.indexed, scan.from_cache);
        let accepted = graph_unread(&self.policy, &map, &scan, &mut stats);
        Ok(Analysis {
            unread_diagram,
            accepted,
            unindexed: scan.uncovered,
            violations,
            suppressions,
            all_files: scan.all_files,
            component_deps,
            deps: scan.deps,
            files: scan.paths,
            stats,
            map,
            flow: scan.flow,
        })
    }

    /// Everything that changes the verdict: the files of the project and the
    /// baseline, as a hash of their names, sizes and times, and every policy
    /// input, wherever it is, as a hash of its content.
    pub fn fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        let mut files: Vec<PathBuf> = crate::relpath::walker(&self.root)
            .build()
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
            .map(|e| e.into_path())
            .collect();
        files.push(self.baseline_path());
        files.sort();
        files.dedup();
        for file in files {
            if let Ok(meta) = std::fs::metadata(&file) {
                (&file, meta.len(), meta.modified().ok()).hash(&mut hasher);
            }
        }
        for input in &self.policy.inputs {
            (&input.path, &input.content).hash(&mut hasher);
        }
        hasher.finish()
    }
}

/// What a policy says of a scan.
pub struct Judgment {
    pub violations: Vec<check::Violation>,
    /// The inline suppressions that excused violations, with them: the
    /// violations the policy produces besides `violations`.
    pub suppressions: Vec<check::HonouredSuppression>,
    pub component_deps: Vec<check::ComponentDep>,
    pub stats: check::Stats,
    pub map: ComponentMap,
    /// Why the diagram the policy names could not be read, when the judging
    /// went on without it: the `diagram` rule was not judged.
    pub unread_diagram: Option<String>,
}

impl Judgment {
    /// Every violation the policy produces, excused by a suppression or not.
    pub fn produced(&self) -> impl Iterator<Item = &check::Violation> {
        self.violations
            .iter()
            .chain(check::excused(&self.suppressions).map(|(_, v)| v))
    }
}

pub struct Analysis {
    pub violations: Vec<check::Violation>,
    /// As [`Judgment::suppressions`].
    pub suppressions: Vec<check::HonouredSuppression>,
    /// Every source file no indexer read, accepted or not: the report leaves
    /// the accepted ones out, but nobody saw their imports, so what `suggest`,
    /// `impact`, `why` and `baseline` say about them stays careful.
    pub unindexed: Vec<String>,
    /// The gaps the entries of `accepted_gaps` accept, by entry.
    pub accepted: Vec<report::AcceptedGap>,
    /// Every file that is not excluded, source or not.
    pub all_files: Vec<String>,
    pub component_deps: Vec<check::ComponentDep>,
    pub deps: Vec<lang::Dep>,
    pub files: Vec<String>,
    pub stats: check::Stats,
    pub map: ComponentMap,
    /// As [`Judgment::unread_diagram`].
    pub unread_diagram: Option<String>,
    /// The references of the index by the definition that holds them, when the scan
    /// built them ([`Project::analyze_with_flow`]).
    pub flow: Option<crate::flow::Flow>,
}

/// How many files a line about test code that was not told apart names.
const PARTS_SHOWN: usize = 3;

/// One line for each kind of doubt about test code, with the files it holds.
fn parts_reasons(doubts: &[(String, lang::parts::Doubt)]) -> Vec<check::Unjudged> {
    let mut by_kind: std::collections::BTreeMap<lang::parts::Doubt, Vec<&str>> =
        std::collections::BTreeMap::new();
    for (file, doubt) in doubts {
        by_kind.entry(*doubt).or_default().push(file);
    }
    by_kind
        .into_iter()
        .map(|(doubt, mut files)| {
            files.sort_unstable();
            // A file with several modules of one doubt is named once.
            files.dedup();
            let named = check::name_first(
                &files,
                PARTS_SHOWN,
                ", ",
                |file| file.to_string(),
                |more| format!(" and {more} more"),
            );
            check::Unjudged::new(doubt.reason(&named)).in_files(files)
        })
        .collect()
}

/// What `scan` left out of the graph, into `stats`: the files no indexer
/// covered, the imports it did not resolve and, when tests are parts, the files
/// whose parts it could not tell. Every answer about the graph reports them; the
/// gaps the entries of `accepted_gaps` accept are returned apart, by entry.
pub fn graph_unread(
    policy: &Policy,
    map: &ComponentMap,
    scan: &scan::Scan,
    stats: &mut check::Stats,
) -> Vec<report::AcceptedGap> {
    let cannot_run = scan.cannot_run();
    // A file easement could not read is accepted like one no indexer covered.
    let decided = map.decide_uncovered(&scan.unread_sources(), &cannot_run);
    stats.uncovered = decided.open;
    stats.unreadable = map.decide_uncovered(&scan.unreadable, &cannot_run).open;
    stats.unavailable = scan.unavailable.clone();
    let unresolved = &scan.unresolved_imports;
    let imports = matching::decide_imports(&policy.config, &as_matched(unresolved));
    stats.imports_gaps = unresolved_reasons(imports.open.iter().map(|&i| &unresolved[i]));
    stats.graph_imports_gaps = unresolved_reasons(unresolved);
    if policy.config.tests.is_some() {
        stats.parts_gaps = parts_reasons(&scan.parts_doubts);
    }
    let accepted_gap = |entry: usize, files: Vec<String>, places| {
        let (provenance, line) = policy.top_item("accepted_gaps", entry);
        let accepted = &policy.config.accepted_gaps[entry];
        report::AcceptedGap {
            kind: accepted.kind(),
            because: accepted.because().to_string(),
            provenance,
            line,
            count: (!files.is_empty()).then_some(files.len()),
            files,
            places,
        }
    };
    let files = decided
        .accepted
        .into_iter()
        .map(|(entry, files)| (entry, accepted_gap(entry, files, Vec::new())));
    let imports = imports.accepted.into_iter().map(|(entry, accepted)| {
        let mut places: Vec<check::Place> =
            accepted.iter().map(|&i| unresolved[i].place()).collect();
        places.sort();
        places.dedup();
        let mut files: Vec<String> = places.iter().map(|p| p.file.clone()).collect();
        files.dedup();
        (entry, accepted_gap(entry, files, places))
    });
    // In the order of the entries.
    let mut accepted: Vec<(usize, report::AcceptedGap)> = files.chain(imports).collect();
    accepted.sort_by_key(|(entry, _)| *entry);
    accepted.into_iter().map(|(_, gap)| gap).collect()
}

/// The imports `scan` did not resolve that `config` does not accept.
pub fn open_imports<'a>(config: &Config, scan: &'a scan::Scan) -> Vec<&'a scan::Unresolved> {
    let unresolved = &scan.unresolved_imports;
    let decided = matching::decide_imports(config, &as_matched(unresolved));
    decided.open.iter().map(|&i| &unresolved[i]).collect()
}

/// The imports `scan` did not resolve, as an entry of `accepted_gaps` matches them.
fn as_matched(unresolved: &[scan::Unresolved]) -> Vec<matching::UnresolvedImport<'_>> {
    unresolved
        .iter()
        .map(|import| matching::UnresolvedImport {
            file: &import.file,
            specifier: &import.import.specifier,
            cause: import.cause,
            close: close_of(import.cause, import.explained),
        })
        .collect()
}

/// How to close the gap of an import unresolved for `cause`, as its language
/// `explained` it, or as every unresolved import closes.
fn close_of(
    cause: lang::Cause,
    explained: Option<&'static lang::language::Explained>,
) -> &'static str {
    match cause {
        // What the walk leaves out is the project's to say, in every language.
        lang::Cause::Unwalked => {
            "stop hiding the file (generated code the project imports belongs in `target_only`), or review those dependencies by hand"
        }
        _ => explained
            .and_then(|explained| explained.close)
            .unwrap_or(report::CLOSE_UNRESOLVED),
    }
}

/// The gap of the names a file writes from a file of another component whose ways
/// through re-exports went past [`lang::WAYS_BOUND`]: no surface of that component
/// was judged by a way, though one may keep the name closed (ADR-0011).
fn unlisted_ways(map: &ComponentMap, deps: &[lang::Dep]) -> Vec<check::Unjudged> {
    let mut places: Vec<(check::Place, String)> = deps
        .iter()
        .filter(|dep| dep.unlisted_ways && crosses(map, dep))
        .map(|dep| {
            let name = dep
                .mentions
                .iter()
                .filter(|mention| mention.line == dep.line)
                .find_map(|mention| mention.called.as_ref().map(ToString::to_string))
                .unwrap_or_else(|| dep.specifier.clone());
            (check::Place::new(relpath::slash(&dep.file), dep.line), name)
        })
        .collect();
    if places.is_empty() {
        return Vec::new();
    }
    places.sort();
    places.dedup();
    let named = check::name_first(
        &places,
        IMPORTS_SHOWN,
        ", ",
        |(place, name)| format!("{place} (`{name}`)"),
        |more| format!(" and {more} more"),
    );
    vec![
        check::Unjudged::new(format!(
            "{} name(s) came through more ways of re-exports than easement lists (it enters at most {} modules), so whether a surface of the component that defines each keeps it closed was not judged: {named}",
            places.len(),
            lang::WAYS_BOUND
        ))
        .in_files(places.iter().map(|(place, _)| place.file.clone()))
        .at(places.into_iter().map(|(place, _)| place)),
    ]
}

/// Whether `dep` leaves one component for another.
fn crosses(map: &ComponentMap, dep: &lang::Dep) -> bool {
    let to = match crate::decision::target_meant(map, dep) {
        lang::Target::Internal(unit) => map.component_of_unit(&unit),
        lang::Target::External(_) => None,
    };
    matches!((map.component_of_unit(&dep.from), to), (Some(from), Some(to)) if from != to)
}

/// How many imports the line about those the indexer did not resolve names.
const IMPORTS_SHOWN: usize = 3;

/// One line for each cause of the imports whose dependency is not in the graph, as
/// the language of each explains it: how many, what usually brings the cause about,
/// the first few by file and line, the place of every one of them and, where the
/// language says it, how to close it.
pub fn unresolved_reasons<'a>(
    imports: impl IntoIterator<Item = &'a scan::Unresolved>,
) -> Vec<check::Unjudged> {
    type Key = (lang::Cause, Option<&'static lang::language::Explained>);
    let mut by_cause: std::collections::BTreeMap<Key, Vec<&scan::Unresolved>> =
        std::collections::BTreeMap::new();
    for unresolved in imports {
        by_cause
            .entry((unresolved.cause, unresolved.explained))
            .or_default()
            .push(unresolved);
    }
    by_cause
        .into_iter()
        .map(|((cause, explained), imports)| {
            let mut places: Vec<check::Place> =
                imports.iter().map(|unresolved| unresolved.place()).collect();
            // Named in the order `places` keeps them in, each once.
            places.sort();
            places.dedup();
            let named =
                check::name_first(&places, IMPORTS_SHOWN, ", ", ToString::to_string, |more| {
                    format!(" and {more} more")
                });
            let n = places.len();
            let what = match cause {
                lang::Cause::NoTarget => format!("the indexer did not resolve {n} import(s)"),
                lang::Cause::Unwalked => format!(
                    "the index takes {n} import(s) to a file of the project that easement does not read: `.gitignore`, `.ignore` or git's excludes hide it"
                ),
                lang::Cause::Wildcard => format!(
                    "the index ties {n} import(s) only to a wildcard declaration, and none names a file of the project or a package"
                ),
                lang::Cause::SideEffect => {
                    format!("the index holds nothing of {n} import(s) for side effects alone")
                }
                lang::Cause::Computed => {
                    format!("the target of {n} import(s) is computed at run time")
                }
                lang::Cause::ImportCall => {
                    format!("the index holds no module of {n} call(s) that import one")
                }
            };
            let because = explained.map_or(String::new(), |explained| {
                format!(" ({})", explained.because)
            });
            check::Unjudged::new(format!(
                "{what}, so the dependencies they write were not checked{because}: {named}"
            ))
            .in_files(imports.iter().map(|unresolved| unresolved.file.as_str()))
            .at(places)
            .closed_by(close_of(cause, explained))
        })
        .collect()
}
