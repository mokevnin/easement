# Configuration and rules

[Documentation](README.md) · [Project overview](../README.md)

- [easement.yml](#easementyml)
- [Rules](#rules)
  - [Public API](#public-api)
  - [Named surfaces](#named-surfaces)
  - [Instances of one component](#instances-of-one-component)
  - [Slices](#slices)
  - [Who may import a component](#who-may-import-a-component)
  - [Layers and forbidden dependencies](#layers-and-forbidden-dependencies)
  - [Reaching through others](#reaching-through-others)
  - [External modules](#external-modules)
  - [Required imports and files](#required-imports-and-files)
  - [Files and directives](#files-and-directives)
  - [Symbols](#symbols)
  - [Tests](#tests)
  - [Coupling limits](#coupling-limits)
  - [Strict mode](#strict-mode)
  - [The diagram is the rule](#the-diagram-is-the-rule)
  - [Declared dependencies](#declared-dependencies)
  - [Names of types](#names-of-types)
  - [Unused files](#unused-files)
  - [Cycles](#cycles)
  - [Policy examples](#policy-examples)
  - [Warnings](#warnings)
  - [Suppressions](#suppressions)

## easement.yml

`easement.yml` lives in the project root; all paths are relative to it.

```yaml
version: 1

components:
  handler:    { in: internal/handlers }
  service:    { in: "internal/services/**" }
  repository: { in: "internal/domain/*/repository" }
  model:      { in: internal/models }

common: [model]

rules:
  handler: { may_depend_on: [service] }
  service:
    may_depend_on: [repository]
    because: services never talk HTTP

exclude: ["**/*_test.go"]
```

- **components**: a component's name is anything without a `,`, which easement uses to list the components of a cycle. An `in` pattern (a glob or a list of globs) names a module, whether it is a directory or a file: `src/app/cli` covers the `cli/` directory with everything below it and a file `cli.py`. `*` stays within one directory, `**` crosses directories. When several components match a file, the one with the higher `priority` wins (default 0), then the longest pattern, so a single file can be carved out of a larger component. `except` lists patterns a component gives up: its files matching them belong to the next component that matches, if any. `part` makes a component own a part of those files, such as the Cargo feature `feature/fake` (see `packages`).
- **owner**: who to ask about a component and its rules, such as `owner: "@acme/payments"`. It is printed under each violation the component's code raises, given in `--format json` as `owners` by component (look up a violation's `from`), and shown by `easement explain`.
- **optional**: every `in` pattern has to match a file, and one that matches nothing (a directory renamed, a typo, files that `exclude` or `.gitignore` hide) fails as `unmatched` at its line in `easement.yml`, so a boundary cannot vanish while the check stays green. `--diff` and `--scope` still report it, the baseline never accepts it, and it cannot be suppressed. `optional: true` lets a component be empty for now; the `tests` component of `tests: auto` is optional.
- **rules**: an allow-list. A component may depend on itself, on `common` components and on what `may_depend_on` lists — nothing else. `because` is printed with every violation of the rule, so the reader (or an agent) learns where the code should go instead.
- Files outside every component are not checked, unless `strict: true` turns them into `orphan` violations. External modules are checked only where a rule says so, see [External modules](#external-modules).
- **target_only**: globs of generated files that stay in the graph as targets but are never checked as sources. Components can own them (`web-generated: { in: src/generated }`), and rules can allow or forbid importing them (`must_not_depend_on: [web-generated]`); their own imports, symbol uses and directives are not checked. `exclude` wins when a file matches both, and then importing it fails.
- **accepted_gaps**: evidence gaps the policy accepts as a decision about the code, so that `check --require-evidence` passes on them while every report still names them (see [Indexers](languages.md#indexers)). Each entry names the `kind` of gap it accepts, as the report names it, and needs a non-empty `because`. `kind: uncovered` accepts source files no indexer covers, by `files` (a glob or a list of globs): build helpers, the other half of a build-tag pair. `kind: unresolved_imports` accepts the imports whose target is computed at run time (`import.meta.glob('./locales/*.json')`, `` import(`./plugins/${name}.js`) ``, `importlib.import_module(name)`) that a human has reviewed: every such import of `file` (the importing file, relative to the root, with no glob) written as `specifier` (the text the report gives in `places[].specifier`, exactly), wherever it stands in the file, so the entry survives edits around it and never accepts a computed import nobody reviewed. Only a gap that is a decision about the code can be accepted: the other kinds are faults of the tool or the environment, or have a fix their `close` names, so an entry of another `kind` fails to load, and so does one without a reason. Files whose indexer cannot run on this platform (`cannot_run`) are never accepted, since the policy describes the code, not the machine. An entry that accepts nothing fails as `unmatched` at its line, like an `in` pattern that matches no file; one whose globs name files of a language whose indexer cannot run here is not judged, since such an index cannot tell, and neither is an `unresolved_imports` entry for a file no indexer read. An `unresolved_imports` entry that names an import unresolved for another cause (a missing file, say) accepts nothing either: its message says how that cause closes.

  ```yaml
  accepted_gaps:
    - { kind: uncovered, files: "tools/**", because: build helpers with no go.mod on purpose }
    - { kind: uncovered, files: ["**/race_on.go", "**/embed_none.go"], because: the other half of a build-tag pair }
    - { kind: unresolved_imports, file: src/i18n.ts, specifier: "./locales/*.json", because: locales load by language at run time }
  ```

- **exclude**: globs to skip, for the whole project. `.gitignore` is honoured and `node_modules` is always skipped. Excluded files are not checked at all, and a checked file that imports one fails as `excluded`, since no rule would see that dependency (an indexer has to index the excluded file to resolve the import; files that `.gitignore` hides are never read, and an import the index takes to one is an `unresolved_imports` evidence gap that says so): generated code the project imports belongs in `target_only`, and hand-written code that only the rules should skip (such as `config/initializers`) in a component or in `unowned`. To hold tests to rules of their own, see [Tests](#tests).

## Rules

Every violation carries a rule id, used in the JSON report, the baseline and suppressions.

| Rule | Fails when |
|---|---|
| `dependency` | a component imports one that its `may_depend_on` does not list |
| `privacy` | a component imports a path of another component outside that component's `public` API |
| `cycle` | components covered by `no_cycles` depend on each other in a cycle |
| `external` | a component uses an external module its rule does not allow, or a file uses one the top-level `forbid_external` forbids it |
| `metric` | a component exceeds `max_fan_out` or `max_instability` |
| `orphan` | with `strict: true`, a checked file belongs to no component |
| `isolation` | an instance of an `isolated` component imports another instance, or an import crosses slices of a named placeholder |
| `required` | a directory of a component lacks an import, a file or a directive its rule requires |
| `file` | a component holds a file its `forbid_file` rule forbids |
| `symbol` | a component uses a name its `forbid_symbol` rule forbids, or one outside the `public_symbols` of another component |
| `suppression-reason` | an inline suppression has no reason |
| `unused-suppression` | a rule an inline suppression names matches no violation on its line, or cannot be suppressed (`dependency`, `privacy`, `external`, `isolation`, `symbol`, `excluded`, `naming`, `implementation` and `undeclared` can be) |
| `unmatched` | an `in` pattern of a component matches no file of the project, a `part` names no part the scan found, an `entry` pattern matches no file, an entry of `accepted_gaps` accepts nothing, a `forbid_symbol` name can never fire, a glob or a set of components covers none, or a set is never named |
| `excluded` | a component imports a file that `exclude` hides |
| `reach` | a component reaches one its `must_not_reach` names through a chain of imports |
| `unused` | with `entry`, a file of a component that no chain of imports from an entry reaches |
| `naming` | a component defines a type whose name another component's `defines` claims |
| `implementation` | a component holds a type that implements or extends a type of a component whose `allow_implementers` does not list it |
| `diagram` | a dependency between components has no arrow in the `diagram` |
| `undeclared` | with `manifests`, a file imports an external module the nearest manifest does not declare |
| `example` | a policy example in `examples` (a dependency or a use of a name) gets another decision than it expects, or names a path no component owns |
| `unused-allowance` | under `check --suggest`, a `may_depend_on` entry no import uses, the ones `suggest --patch` would remove |

In `--format json` each violation carries `rule`, `file`, `line`, `from`, `to`, `target`, `specifier` (what the import names: the file of the project or the external module the index resolved it to) and `message`, and, where they apply: `because`, the reason the policy writes for what the violation breaks; `resolution`, for an import of a name that several places declare, how certain its target is: `ambiguous` when the copies are in different components, `same_scope` when they are in one (see [Indexers](languages.md#indexers)); `evidence`, every dependency behind it as `{file, line}`; `reexported_by`, for a name written through a module of another component that re-exports it, or through an alias another component defines, those components; `chain`, for a `reach` or a `cycle`, the shortest chain of dependencies that shows it as typed `hops` `{file, line, from_component, to_component}` (`null` for a file of no component), labelled `witness: shortest` because it is one chain among those that may exist; and `provenance`, where the policy writes the clause it breaks: the field path in the merged policy, such as `rules.web.must_not_depend_on[1]`, the policy `input` that defines it, relative to the root (a file `extends` names, for one), and, when a glob or a set brings the clause to the component, `through`: those globs and sets as written, the key of the rule first (`["api-*", "@drivers"]`).

### Public API

```yaml
components:
  billing:
    in: src/billing
    public: [src/billing/index, src/billing/api]
    because: billing internals change without notice
```

Other components may import only the public paths (`src/billing/index.ts`, anything under `src/billing/api`); code inside `billing` reaches its own internals freely. A component without `public` is open, unless it declares [named surfaces](#named-surfaces).

### Named surfaces

```yaml
components:
  billing:
    in: src/billing
    public: src/billing/api
    surfaces:
      admin: { in: src/billing/admin, importers: [jobs], because: maintenance only }
```

A named surface opens part of a component to the components it lists, and to no others: `jobs` may import `src/billing/admin`, `checkout` only `src/billing/api`. Both still depend on `billing`, one component with one owner, one place in cycles and one set of metrics. The grants decide first, then `allow_importers`, then the surfaces: a path is open when it is in `public` or in a named surface that lists the importer. Otherwise the import fails as `privacy`, naming the surface and who may use it:

```text
src/checkout/cart.ts:1: checkout -> billing: src/billing/admin/refund.ts is billing's admin surface, open to jobs (written as src/billing/admin/refund.ts) [privacy]
```

A name written through a re-export or an alias in another component is judged at the file by which it enters this one: the first re-exporting module or alias of this component on the way, else the file that defines it. A barrel of `jobs` that re-exports `src/billing/admin` does not open it to the components that import the barrel. Modules that re-export each other densely (`use super::*`, `export *` in cycles) can give a name more ways than easement lists: past 10,000 modules entered for one name, it lists none, judges no surface by one, and says so as an `unlisted_ways` evidence gap at the line that writes the name, when that line and the name are in different components. `accepted_gaps` never accepts it, since it is a limit of easement: write the name from a module nearer the one that defines it, or untangle the re-exports. A component with `surfaces` and no `public` has an empty public surface: only its named surfaces are open. A path in `public` and in a named surface is public; a path in several named surfaces is open to all their importers. Surface paths must lie inside the component's `in`, outside its `except`, and take no placeholders, and `importers` must name components, each also in `allow_importers` when the component has it. Test code obeys surfaces too: list `tests` where it needs one. `explain` lists the surfaces of a component, `why` says which of them a dependency may go through, and `propose` names the ones open to the proposing component when a path is outside them all (`public_surface` and `named_surfaces` in `--format json`).

### Instances of one component

```yaml
components:
  pages:
    in: "src/pages/*"
    isolated: true
    because: pages ship as separate bundles
```

Each directory that `src/pages/*` matches is an instance, and instances of an `isolated` component must not depend on each other: `src/pages/contacts` cannot depend on `src/pages/segments`. A file `contacts.tsx` and a directory `contacts/` are the same instance. Every `in` pattern of an isolated component needs a `*` or a [placeholder](#slices) to tell the instances apart, and no `**`. Violations are the `isolation` rule and can be suppressed inline; `because` of the component is printed with them.

### Slices

```yaml
components:
  ui:   { in: "src/features/<feature>/ui" }
  data: { in: "src/features/<feature>/data" }
  api:  { in: "src/features/*/api" }

rules:
  ui: { may_depend_on: [data, api] }
```

A named placeholder such as `<feature>` matches one directory, like `*`, and remembers which. When both ends of an import name the same placeholder, they have to fill it the same way: `src/features/orders/ui` may use `src/features/orders/data` but not `src/features/billing/data`, nor the `ui` of another feature. Write `*` where any slice will do: every `ui` may use the `api` of any feature. A file `orders.kt` and a directory `orders/` are the same slice.

```text
src/features/billing/ui/Pay.kt:2: ui -> data: <feature> differs (billing imports orders: src/features/orders/data/Repo.kt) [isolation]
```

A placeholder is a whole path segment of `a-z` and `_`; a pattern may hold several, each name once, none after `**`. Placeholders work only in `in`. Violations are the `isolation` rule and can be suppressed inline.

### Who may import a component

```yaml
components:
  ee:
    in: internal/ee
    allow_importers: [wiring]
    because: ee is licensed separately
```

Only the listed components (and `ee` itself) may import `ee`, even when `common` or `layers` would let everyone in. This is the other side of `may_depend_on`: write it where the rule is about the one being imported. The violation reads `pages -> ee: ee may be imported only from wiring`.

### Who may implement a component

```yaml
rules:
  ports:
    allow_implementers: [adapters, tests]
    because: ports are implemented only by adapters and test doubles
```

Only the listed components (and `ports` itself) may hold a type that implements or extends a type of `ports`, directly or through any chain of ancestors: `class SqlRepo extends Base`, where `Base implements OrderRepository`, is an implementation of `OrderRepository`, and so is an interface that extends it. Any other fails as `implementation` at the definition of the type, with the rule's `because`: `cache -> ports: CachedRepo implements ports' OrderRepository; ports may be implemented only in adapters, tests`. Unset means no limit; `[]` leaves only `ports` itself, as the same-component grant means it, so another instance of an `isolated` component is not itself. Test code is not exempt: list `tests` to let test doubles in. The items name components, and may be globs and sets; anything else fails to load. A list that never fires is no error.

An implementation is not a dependency: it holds whether or not the code writes the supertype's name, and it never enters `may_depend_on`, reach, cycles or the coupling metrics. It is read from the relations the index declares between types, closed over every chain of ancestors whatever the indexer gives (scip-python gives the direct bases alone): Java, C#, Python and TypeScript classes. The rest leave it unjudged, and the report says so as an `implementation` evidence gap that names the rule, the language, the cause and the files, and `--require-evidence` fails:

- a Go type implements an interface by having its methods, which declares nothing, so once the component defines Go types every Go file outside the components that may implement it is a gap;
- the indexes of Rust, PHP and Ruby, and the adapters of Kotlin and Swift, declare no implementations; implementing a type writes its name there, so a file of these languages that depends on the component, outside the components that may implement it, is a gap;
- scip-typescript gives an interface declaration, a class expression or a class that implements a type alias no relations, so one that writes a name of the component (directly, or through an alias that stands for it), outside the components that may implement it, is a gap at its line;
- scip-java gives an anonymous class no type, only its methods relations to the methods they implement, so one whose method implements a method of a type of the component, outside the components that may implement it, is a gap at that method. An anonymous class that implements no method of it is not seen.

A class declared inside a function or a method is judged as any other.

A supertype outside the project (a framework base class) is not judged. The violation can be suppressed inline at the definition and is recorded by the baseline; `--diff` keeps it when the definition of the type, of the supertype or of any type between them changed, so a base class that comes to implement the port fails its subclasses. `review` lists a component added to or removed from `allow_implementers`, or the key set or unset, as a constraint loosened or tightened, and `explain` shows the component's `allow_implementers`.

### Globs and sets of components

Where the policy lists components, it may write a glob over component names, or a named set from `sets`:

```yaml
sets:
  drivers: [api-site, api-external, runner, 'cli-*']
components:
  usecase:
    in: internal/usecase
    allow_importers: ['@drivers', wiring]
  ee-licensekey:
    in: internal/ee/licensekey
    allow_importers: [wiring, 'ee-*']
rules:
  'api-*':
    may_depend_on: [usecase]
```

A glob (`*`, `?`, `[ab]`, `{a,b}`) covers the components whose names match it; `'@drivers'` covers the components the set lists. A set lists component names and globs, never another set. They work in every list of components: `common`, the rows of `layers`, `no_cycles`, the keys of `rules` and their `may_depend_on`, `must_not_depend_on`, `must_not_reach` and `must_depend_on`, `allow_importers`, the `importers` of a named surface, `allow_implementers`, and the `allow` of a top-level `forbid_symbol` or `forbid_external` item. Quote them: YAML reads a bare `*` or `@` as something else. A component's own name wins: a list that writes `'@acme/core'` or `'web*'` names that component when one is so called. A leading `@` is otherwise always a set, so a glob over such names escapes it (`'[@]acme/*'`), and a set whose `@name` is also a component's name fails to load.

They expand when the policy loads, so every rule judges the names as if they were written out: a new `ee-sso` component is let into `ee-licensekey` with no edit. An item keeps its `because` for every component it covers. A rule key that is a glob or a set gives its rule to each component it covers; a component that two keys cover (its own name and a glob, two globs, a set and its member) fails to load, naming both. In `layers`, a glob or a set in place of a name holds the siblings it covers; a closed layer must cover one component.

A glob or a set that covers no component, and a set that nothing names, fails as `unmatched` at its line, as an `in` pattern that matches no file does. `explain` and `why` say which glob or set a clause comes through (``may_depend_on through `api-*` ``), and `provenance` in `--format json` gives the field as written (`rules.'api-*'.may_depend_on[0]`) with the globs and sets in `through`. `review` compares the expanded lists, so what changes is who is let in, not how the list is spelled: a new component a glob takes in is named with the glob it comes through. `suggest --patch` never edits a glob or a set; it names it on stderr, with the allowances no import uses, to remove by hand.

### Layers and forbidden dependencies

```yaml
layers: [handler, service, repository]   # top to bottom

rules:
  handler:
    must_not_depend_on: [repository]
    because: handlers go through services
```

A layer may depend on every layer below it and never on one above. Two more shapes refine that:

```yaml
layers:
  - web
  - [api, jobs]                      # siblings: one layer, never each other
  - { name: service, closed: true }  # the layers above go through it
  - repository
```

A list puts sibling components in one layer: both may use the layers below, neither the other. A closed layer cannot be skipped: `api` may use `service` but not `repository`, which only `service` reaches. A violation says which layer stops it. `may_depend_on` and `common` still allow what they list, but `easement suggest` never proposes adding an import that a layer stops.

`must_not_depend_on` wins over `common` and `layers`, which would allow the dependency; its violations read `handler -> repository is forbidden`. One rule cannot both allow and forbid a component: a component that its `may_depend_on` and `must_not_depend_on` both name, as written or through a glob or a set, is an error when the config loads (``rules.web both allows and forbids `repository` ``).

An item of `must_not_depend_on` and `forbid_external` can carry a reason of its own, which is printed instead of the `because` of the rule:

```yaml
rules:
  core:
    must_not_depend_on:
      - { name: ee, because: core never knows enterprise code }
    forbid_external:
      - { name: moment, because: "moment is deprecated, use date-fns" }
      - lodash
    because: core stays dependency-free   # printed for lodash
```

`may_depend_on`, `must_not_reach`, `may_use_external`, `must_depend_on`, `must_use_external`, `requires_file`, `forbid_file`, `requires_directive` and `forbid_symbol` take the same items; an item of the top-level `forbid_symbol` or `forbid_external` may also take `allow` and `allow_in` (below). For the allow-lists the reason says why the dependency is allowed and is shown by `easement explain`.

Quote a reason that contains a comma or a colon.

### Reaching through others

```yaml
rules:
  domain:
    may_depend_on: [util]
    must_not_reach:
      - { name: http, because: the domain knows no transport }
  util: { may_depend_on: [http] }
```

`must_not_reach` forbids a dependency the way `must_not_depend_on` does, and also every chain of imports that leads there through other files: `domain` may use `util` and `util` may use `http`, but `domain` must not end up depending on `http` through it. The rule fails even though every hop on its own is allowed. Files of no component count as hops, so a chain cannot slip through an unowned file. A rule whose `may_depend_on` names a component its `must_not_reach` also names, as written or through a glob or a set, is an error when the config loads (``rules.domain both allows `http` and forbids reaching it``), and so is one whose `must_not_reach` names the component itself.

A direct import is a `dependency` violation (`domain -> http is forbidden`); a chain is one `reach` violation per pair of components, at its first import, with the shortest chain and every hop:

```text
src/domain/Order.kt:2: domain reaches http through util: src/domain/Order.kt:2 -> src/util/Retry.kt:2 -> src/http/Client.kt [reach]
```

By default an import takes everything its file imports: calling one pure function reaches what any other function of that file uses. `reach: symbols` (top level) follows the definitions a call references instead, from the method or function that holds the call to the one it names, so `Document.host(uid)` reaches what `host` uses and not what `Document.fetch` does. What a file holds outside its methods (a class body, constants) is reached whenever one of its methods is. A class or constant used with no method named (a receiver the indexer cannot type) may run any method of its file, and a package import reaches the files of the package that no reference names, so such a chain stays. A file the index gave no ranges (Kotlin and Swift, which have no index, or an indexer that reports none), a symbol that several files define, and an import that no reference accounts for keep reaching as a whole file: the chains only get shorter, never lost. `why` and `impact` still follow files (`impact --diff` reads the ranges whatever `reach` says, to name the callers of what a change touched). The chains read as before, at `file:line`.

```yaml
reach: symbols
```

Break any hop to fix it. The baseline keys a chain by its two components, so other files on it do not make it new debt, and `--diff` reports it when a changed line is one of its hops. It cannot be suppressed inline.

### External modules

```yaml
rules:
  domain:
    forbid_external: [moment, "@acme/*", net/http]
  ui:
    may_use_external: [react, lodash]
```

`forbid_external` lists modules the component must not use. `may_use_external` is an allow-list: everything else is a violation; without it any external module is fine. A pattern covers submodules, split where the importing file's language splits a module name (`/` in Go and TypeScript, `.` in Python, Java, Kotlin, C# and Swift, `::` in Rust and Ruby, `\` in PHP): `lodash` covers `lodash/fp` but not the package `lodash.debounce`, `@mantine/core` covers `@mantine/core/styles.css`, `java.util` covers `java.util.List`, `serde` covers `serde::Deserialize`. The standard library counts as external in Go, Python, Java and Rust, so an allow-list has to name it: `$std` stands for the standard library of the importing file's language, in `may_use_external` (`[$std, lodash]`) and in `forbid_external`. It knows Go (a package path without a domain), Python (`sys.stdlib_module_names`, and the modules removed since 3.8), Java (the JDK: `java`, `javax`, `jdk`, `sun`, `org.w3c`, …), Kotlin (`kotlin` and the JDK), Rust (`std`, `proc_macro`) and C# (`System`). PHP counts a class of no namespace as its own (`DateTime`, `PDO`), and Swift the modules of the toolchain and Apple's SDKs (`Foundation`, `SwiftUI`, …). In TypeScript and Ruby it matches nothing: Node's own modules never reach the rules as external modules, so an allow-list need not name them, and Ruby's core classes cannot be told from a gem's. When a rule with `$std` covers such files, the report says so as a `std_unknown` evidence gap. The reason of the matching item is printed with a violation, else the `because` of the rule.

A top-level `forbid_external` of the same items applies to every checked file, components and the files that belong to no component alike, and matches a module as a component's own list does; a component's own `forbid_external` adds to it. A module forbidden across the project is written once instead of in every rule, so a component added later cannot be left without it. An item takes `allow`, the components that may use the module all the same, and `allow_in`, globs of files or directories (as `in` patterns) whose files may, whatever component owns them, as an item of the top-level `forbid_symbol` does (below):

```yaml
forbid_external:
  - name: github.com/samber/do
    allow: [wiring]
    because: no domain module or handler sees the DI container
  - name: dayjs
    allow_in: [src/utils/datetime.ts]
    because: dates go through src/utils/datetime.ts
```

Every other use is an `external` violation that names who may use the module and gives the item's reason (`web -> external dayjs is forbidden (only src/utils/datetime.ts may)`, `unowned files -> external …` for a file of no component), and its `provenance` points at the item. A grant lifts the top-level item alone: the component's own `forbid_external` and `may_use_external` still apply. With `packages`, a manifest that declares a forbidden module fails as well, unless the grants cover the manifest (`allow_in: [web/package.json]`). A module the project never uses stays silent; an `allow_in` pattern that matches no file fails as `unmatched`. A component whose `may_use_external` lists a module that an item forbids it (the module or one inside it), with neither `allow` letting the component in nor an `allow_in` pattern reaching into its files or holding them, fails to load, naming both places: read alone, either line would mislead. The other load errors are those of the top-level `forbid_symbol`: `allow` and `allow_in` work only at the top level, an item must let someone in when it has either, `allow` names known components and none whose own `forbid_external` forbids the module, an `allow_in` pattern lies inside no such component, and a module listed twice where one item has a grant is ambiguous. `explain` on a path lists the items that bind it (`forbid_external` in `--format json`), each with what lets it use the module, if anything, and the `provenance` of that grant, and `review` judges an item by who may use the module, as it does a forbidden name. A policy example with `external:` is judged by the top-level list as by the rules.

### Required imports and files

```yaml
rules:
  resources:
    must_depend_on: [shared]
    must_use_external:
      - { name: goverter, because: mappers are generated with goverter }
    requires_file: [README.md]
```

The other side of `may_depend_on`: what a component must do rather than may. Every directory that holds checked files of the component is a unit, and some file in the unit has to import each listed component and external module (a pattern covers submodules, as in `forbid_external`) and the directory has to contain each listed file name or glob (`*_test.go` demands a test). A unit that falls short is one `required` violation per missing item, reported at the first file of the directory. With `src/api/*/resources` as the component, each `resources` directory is checked on its own. The rule cannot be suppressed inline; use the baseline for old debt.

### Files and directives

```yaml
rules:
  ui:
    forbid_file:
      - { name: "*.css", because: styles live in the design system }
  resources:
    requires_directive:
      - { name: "goverter:converter", because: mappers are generated }
```

`forbid_file` fails on every file of the component whose name or path matches a glob (`file` violation, one per file). `requires_directive` is for dependencies that are written as comments rather than imports (`// goverter:converter`, `//go:generate`, `//go:embed`): some file in every directory of the component has to match each regular expression, like `requires_file` does for names. A directory that does not is one `required` violation per missing expression.

### Symbols

```yaml
components:
  db:
    in: internal/db
    public_symbols: [Scoped, Tx]
    because: handlers get a scoped client, never the raw one

rules:
  handler:
    forbid_symbol:
      - { name: "db.Client", because: use db.Scoped so every query is tenant-bound }
```

`forbid_symbol` names what a component must not use, as `module.Name`: the module by its whole path or by the end of it, cut where its language cuts module names, in every language alike (`example.com/app/tags.DeleteIn` or `tags.DeleteIn` in Go, `app::db::client::Client` or `client::Client` in Rust, `app.db.client.Client` or `client.Client` in Python); a short end may match several modules, and the item covers each. A member of a type (a method, a variant, a constant) follows the type it is used through: `db.Client.Query` in Go, `std::sync::atomic::Ordering.Relaxed` in Rust, `Shop::Db::Client.query` in Ruby. `public_symbols` is the other side: other components may use only these names from the component's packages (`only Scoped and Tx`). Both are `symbol` violations at the line of the use and can be suppressed inline. A `forbid_symbol` name that matches no symbol of the index, while one of the same name is defined in a namespace under its qualifier (`I18n.locale` is defined as `I18n::Base.locale`), can never fire, so it fails as `unmatched` at its line in the policy, with the name it probably means, as an `in` pattern that matches no file does. A name the index has never seen stays silent, since forbidding what the code does not use yet is what the rule is for; and nothing is said while an evidence gap leaves the index short.

A top-level `forbid_symbol` of the same shape applies to every checked file: components and the files that belong to no component (`unowned` in `strict` mode) alike, and a component's own list adds to it. Write a name forbidden across the project once, instead of in every rule:

```yaml
forbid_symbol:
  - { name: "I18n::Base.locale", because: the current locale is System.locale }
```

A use in a file no component owns is reported as `unowned files must not use …`; an exception for one line is an inline suppression with a reason, as for any `symbol` violation.

A name that only some components may use is listed once, with `allow`: the components that may use it. Every other use is a violation, in files of no component and in the component that defines the name too, its other packages and the other files of the package that defines it; only a use inside the defining file is no use. `allow` covers every file of a component, each instance of an `isolated` one included, and the message says who may use the name (`web must not use tags.DeleteIn (only usecase and wiring may)`):

```yaml
forbid_symbol:
  - name: example.com/app/internal/domain/contacts/tags.DeleteIn
    allow: [usecase, wiring]
    because: deleting a Tag is the use case internal/usecase/tagdeletion, which checks its use first
```

`allow_in` lets in paths beside components: globs of files or directories relative to the root, as `in` patterns. A file may use the name when its component is in `allow` or its path matches `allow_in`, whatever component owns it, test code and each instance of an `isolated` component included. A closed list of packages that may hold a name then needs no component of its own, and the message names the paths too (`modules must not use ent.Client (only wiring and internal/modules/billing may)`):

```yaml
forbid_symbol:
  - name: example.com/app/ent.Client
    allow: [wiring, runner]
    allow_in:
      - internal/domain/sending/bindings
      - internal/usecase/workspacedeletion
    because: handlers and modules take a scoped client
```

An `allow_in` pattern that matches no file fails as `unmatched` at its line in the policy. `explain` on a file lists the names it may not use and those it may use through `allow` or `allow_in`, with the grant (`symbols` in `--format json`, its `forbidden` and `allowed` each with the `provenance` of the item or of the grant), and the `public_symbols` of the components it may depend on, and `review` lists a pattern added to `allow_in` as loosened and one removed as tightened.

`allow` and `allow_in` work only at the top level; a component's own `forbid_symbol` with either fails to load. So does an item whose `allow` and `allow_in` let no one in (an empty list and no other key, or both empty), an `allow` that names no component, one that lets in a component whose own `forbid_symbol` lists the same name, an `allow_in` pattern with a placeholder, and a name listed twice at the top level where one of the items has `allow` or `allow_in`. An `allow_in` pattern that matches a file of a component whose own `forbid_symbol` lists the same name fails too, naming both places, once the files are read: `check` and the commands that judge the code stop on it.

The indexer resolves every name to its definition, so `db.Client` is matched by what it is, not by how it is spelled: an import alias or a local variable that shadows the package name makes no difference, and a method call on a value of that type (`c.Query()`) counts as a use of `Client`.

Symbol rules judge Go, TypeScript and JavaScript, Python, Rust and Ruby. The qualifier in front of the name depends on the language:

- Go: the import path or its package name;
- TypeScript: the npm package (`lodash.debounce`) or the file without extension (`src/db/client.Client`), a declaration file without `.d.ts`, `.d.mts` or `.d.cts` (`src/types/types.Foo` of `src/types/types.d.ts`);
- Python: the dotted module;
- PHP (not judged yet): the namespace with `\`;
- Java and C# (not judged yet): the namespace with `.`;
- Ruby: the module path with `::` (`ActiveRecord.Rollback`); a method is named by the class or module that defines it (`Shop::Db::Client.connect`) and also counts as a use of it;
- Rust: the crate and module path.

The uses of names that the Java, C# and PHP indexers report are not verified yet, and Kotlin and Swift, which are read with tree-sitter, report none, so easement does not judge them. A `forbid_symbol` that covers files of these languages (the top-level list, or a component's own), and a `public_symbols` component that such a file imports from another component, leave those files unchecked: the report says so as a `symbols` evidence gap that names the rule, the language and the files, and `--require-evidence` fails.

### Tests

```yaml
tests: auto

rules:
  tests:
    may_depend_on: [testhelper, service]
    because: tests reach the database only through testhelper
```

`tests: auto` puts the test files of every language into a component named `tests` (`*_test.go`, `*.test.*` and `*.spec.*` for TypeScript and JavaScript, `test_*.py` and `*_test.py`, `*Test.java`, `*Tests.java`, `*Test.kt`, `*Tests.kt`, `*Test.cs`, `*Tests.cs`, `*Test.php`, `*Tests.swift`, `__tests__/`, and for Rust the `.rs` files of a `tests/`, `benches/` or `examples/` directory, Cargo's integration tests, benchmarks and examples, which are built with the dev-dependencies and are no part of the library or binary, but not of such a directory under `src/`, which is a module of the crate). It beats every other component for those files. For Rust it also takes test-only code, whatever file it sits in: the `#[cfg(test)]` and `#[cfg(all(test, …))]` items of a file (a unit-test module, a `use` for tests, what a macro such as `proptest! {}` writes), a `#![cfg(test)]` file, and the file of a `#[cfg(test)] mod name;` (`name.rs` or `name/mod.rs` in the directory its declaring file owns: that of a `mod.rs`, `lib.rs` or `main.rs`, and for any other file `x.rs` the directory `x/`), together with the file of every `mod name;` that test code declares, all the way down: a `mod sub;` in that file is test code too. A dependency written there, or a symbol used there, is one of `tests`, not of the file's component: the unit tests of a component that has `public_symbols` or `forbid_symbol` are judged by the `tests` rule, not by its own. What it cannot tell is said, not guessed: a module file of test code that is not in the project, a `#[path]` that moves one, an inner `#![cfg(test)]` or a test-only `mod name;` inside an inline module, a file it cannot read and an item whose braces do not match are a `parts` evidence gap, and judged as the file's. `cfg(any(test, …))` is not seen, and `unused` still judges test code as part of its file. Without a `tests` rule tests may import anything, which is the same as not checking them; with one, `may_depend_on` is their allow-list. Name the component `tests` yourself and `tests: auto` refuses to run.

### Coupling limits

```yaml
rules:
  core:
    max_fan_out: 4          # components it depends on
    max_instability: 0.7    # out / (in + out), 0 is stable and 1 is unstable
```

Both count dependencies between components, so `common` components are counted too. A violation names the limit and the components behind it.

### Strict mode

`strict: true` fails on every checked file that belongs to no component, so a new directory cannot slip past the gate unnoticed. `unowned` lists the files and directories that are allowed to belong to none:

```yaml
strict: true
unowned: [ent, cmd, tools]
```

Unlike `exclude`, files in `unowned` are still read, so components can depend on them. `exclude` hides files from the check altogether.

### The diagram is the rule

```yaml
diagram: ARCHITECTURE.md
```

````markdown
```mermaid
flowchart LR
  web --> service --> repository
  repository --> db[(storage)]
```
````

`diagram` points at a Markdown file with a Mermaid `graph` or `flowchart` (or at a bare `.mmd` file). A node is a component when its id or its label is the component's name; other nodes (users, external systems) are left alone. Arrows may be written any way Mermaid draws them (`-->`, `-.->`, `==>`, `--o`, `<-->`, `a & b --> c`, `-- text -->`); lines with no head (`---`, `-.-`) are not dependencies. A dependency between components that the diagram has no arrow for fails as `diagram`, once per pair, at its first import: either the code grew a dependency the picture does not show, or the picture is out of date. The `tests` of `tests: auto` and dependencies on `common` components need no arrow. `easement suggest` lists the arrows no import stands for. The baseline keys a missing arrow by its two components.

### Declared dependencies

```yaml
manifests: true
```

With `manifests`, every external module a file imports has to be a dependency of the nearest manifest above it: `package.json` (any of `dependencies`, `devDependencies`, `peerDependencies`, `optionalDependencies`; `@types/x` counts for `x`) for JavaScript and TypeScript, `go.mod` (`require`, matched by module prefix) for Go, `Cargo.toml` (any dependency table, `-` and `_` alike) for Rust. An import of anything else fails as `undeclared` at its line: it builds only because a dependency of a dependency happens to bring the package, or because the package is installed on this machine. The standard library is never undeclared, and only a package the file names in an import is judged: a symbol the index finds in another package (a re-export such as `serde_core` behind `serde`, a global type such as `NodeJS.Timeout`) is not. A renamed crate (`json = { package = "serde_json" }`) counts under both names. In a monorepo each package's own manifest counts; a `package.json` that declares neither a name nor dependencies (`{"type": "module"}`) is passed over, and one that cannot be read leaves the files under it unchecked, which the report says. When a manifest changes, `--diff` judges the rule in full, so a dependency removed from a manifest fails the unchanged imports of it. Other languages are not checked, since their imports do not name their packages (Python's `yaml` comes from `PyYAML`), and the report says so as a `manifests` evidence gap. The rule can be suppressed inline.

```yaml
packages: true
```

With `packages`, the manifests are checked files, and each dependency one declares is a dependency of it, as one a source file writes is: a component that owns `crates/*/Cargo.toml` is judged on what those say. For `Cargo.toml`, a `path` dependency, or `workspace = true` with a `path` in `[workspace.dependencies]`, is a dependency on the manifest of that package (`imports crates/testkit/Cargo.toml`); anything else is an external crate, spelled as an import spells it (`serde_json`), so `forbid_external` and `may_use_external` apply. `[dev-dependencies]` are test code: with `tests: auto` they belong to `tests`, not to the crate. `[build-dependencies]` and `[target.*.dependencies]` are the crate's own. The violation stands on the line of the dependency in the manifest. `strict` fails on a manifest that no component owns (the root manifest of a workspace too: list it in `unowned`). `package.json` and `go.mod` are read the same way, and no other manifest yet. In a `package.json`, `dependencies`, `optionalDependencies` and `peerDependencies` are the package's own and `devDependencies` are test code; a dependency is the `package.json` of the package of the project that goes by that name (`workspace:`, or the same name in the project), or the one at its `file:` or `link:` path, else an external package (`@scope/pkg` as written, `npm:real@1` as `real`). In a `go.mod`, each `require` is the `go.mod` that declares that module path, or the one in the local directory a `replace` points to, else an external module by its path. A `// indirect` requirement is not judged: the module does not import it itself, and only a `replace` by a relative directory (`./x`, `../x`) makes a module one of the project. `workspace:../x` is a path and `workspace:real@*` or `npm:real@1` an alias of `real`; a `package.json` with no `name` cannot be depended on by name. `go.work` and `pnpm-workspace.yaml` are not read: a package is found by its name or its path. A manifest in a directory that its language's toolchain fills with code not the project's own (Go's `vendor` and `testdata`) does not count as a package of the project; a `package.json` there does. Two manifests that declare one name are a `packages` evidence gap, and a dependency on it is taken for the first. Manifests are told by their file name (`Cargo.toml`, `package.json`, `go.mod`) and not by an extension, so they are not entries of the language registry, which is by extension. The dependencies of `[workspace.dependencies]` are seen only through the member that uses them. A manifest that cannot be read, or a `workspace = true` whose workspace manifest cannot, is a `packages` evidence gap. A `path` that is excluded or outside the project names an external crate.

A Cargo feature is a part of its manifest, `feature/<name>`, and a component can own it with `part`:

```yaml
components:
  fakes:
    in: 'crates/**/Cargo.toml'
    part: feature/fake
    allow_importers: [web, tests]
    because: the fake channel never gets into a release build
```

A component with `part` owns that part of the files `in` matches, and the file itself stays with the component that has none. What turns a feature on is a dependency on it: an item of another feature (`fake = ["storage-api/fake"]` reaches the feature `fake` of `storage-api`, and the package), `features = ["fake"]` in a dependency table, and `default = ["fake"]`, which is the crate's own dependency on its feature, since `default` stays the package itself. A weak `x?/f` reaches the feature `f` of `x` and not `x`. An `optional = true` dependency belongs to what turns it on: the features that name it (`dep:x`, `x/f`) and the implicit feature named after it, which exists unless a `dep:x` names it; the crate does not depend on it until then. The external crates a feature turns on are judged as the component that owns the feature, so `forbid_external` on the crate does not cover a crate only a feature of another component enables. A name in a feature that no dependency table declares is no dependency, and `default` as an item is the package itself. `default-features = false` is not modelled. A `part` that no file of the scan has (a typo, `packages` left off) owns nothing and no rule on it judges anything, so it fails as `unmatched` at its line in `easement.yml`, naming the part it likely means; `optional: true` accepts it. A component with a `part` cannot be `isolated`.

### Names of types

```yaml
components:
  repository:
    in: src/repository
    defines: ["*Repository", "*Repo"]
    because: storage goes through repositories
```

`defines` claims type names for a component: a class, struct, interface or trait whose name matches a glob, defined in another component, fails as `naming` at its definition, with the `because` of the claiming component. A type can be claimed by several components; it has to live in one of them. Types come from the index, so Go, TypeScript, Python, Rust, Java, C#, PHP and Ruby are checked; Kotlin and Swift files are read without one, and the report says their names were not checked. In Ruby a module is a type too, and a class reopened in another component counts as defined there. The rule can be suppressed inline. Which components may implement or extend the types a component holds is [`allow_implementers`](#who-may-implement-a-component).

### Unused files

```yaml
entry: [cmd, src/main.ts]
warn: [unused]          # report first, gate later
```

With `entry`, a checked file of a component that no chain of imports reaches fails as `unused`, at its first line: code nothing runs. An agent may delete such a file, so the rule counts a file as used whenever it cannot be sure. The chains start from:

- the `entry` files, and the files that `package.json` names in `main`, `module`, `types`, `bin` and `exports`;
- test files (`*_test.go`, `*.test.*`, `test_*.py`, `conftest.py`, …, with or without `tests: auto`) and files of no component, which are mostly scripts;
- what a toolchain runs by convention: a Go `package main`, `__main__.py`, `setup.py`, `build.rs`, Rust's `src/main.rs`, `src/lib.rs`, `src/bin`, `examples`, `benches` and `tests`, `.d.ts`, `.d.mts` and `.d.cts` declarations, `package-info.java`;
- `target_only` and excluded files, whose own imports count too;
- what a framework loads by convention, in a package whose `package.json` lists it in `dependencies` or `devDependencies`, below that package's directory and not in a package nested in it. SvelteKit (`@sveltejs/kit`): the `+page`, `+page.server`, `+layout`, `+layout.server`, `+server` and `+error` files of `src/routes`, the hooks (`src/hooks.*`, or an `index` in a directory of that name), `src/instrumentation.server.*`, `src/params/*`, the service worker (`src/service-worker.*` or `src/service-worker/index.*`), `src/app.d.ts`, `svelte.config.*` and `vite.config.*`. Next.js (`next`): the `page`, `layout`, `template`, `loading`, `error`, `global-error`, `not-found`, `forbidden`, `unauthorized`, `route`, `default` and metadata files (`sitemap`, `robots`, `manifest`, `icon`, `apple-icon`, `opengraph-image`, `twitter-image`) of `app/`, everything under `pages/`, both at the package root or under `src/`, `middleware.*`, `proxy.*`, `instrumentation.*` and `instrumentation-client.*` beside them, and `next.config.*`.

The report names the frameworks it recognised, by package (`frameworks` in `--format json`, each with its `name`, `package` and `dependency`). It does not guess where a convention may be moved: when a framework's config file may set what moves it (SvelteKit's `kit.files`, Next.js's `pageExtensions`, found by the key in its text) or cannot be read, and when a `package.json` cannot be read or parsed, it takes every file of that package as used and says so as an `unused` evidence gap.

Imports for a side effect (`import "./polyfill"`), `require` and `import()` of relative paths are followed in JavaScript and TypeScript. Go is judged by package, as it compiles: a file of a package that something imports is used. Python runs the `__init__.py` of every package above a module. An `entry` pattern that matches no file fails as `unmatched`, since it would make everything it reaches look unused.

A file that another framework, dependency injection or reflection loads by name looks unused: add it to `entry`. The rule judges Go, TypeScript, JavaScript, Python, Rust, Java, C# and PHP, each checked against its indexer. It takes a language's files as used, and says so as an `unused` evidence gap, when an indexer left some of them uncovered, for Java beside Kotlin (which uses Java classes of its package without an import), and for Kotlin, Swift and Ruby. In `--diff` mode a new file nothing imports is reported; a file left dead by removing its last import is not, because no changed line points at it, so run the full check too. When a manifest changed, `--diff` judges the rule in full, since a manifest says what its package runs or exports and which framework loads its files. Start with `warn: [unused]` on an existing codebase.

### Cycles

```yaml
no_cycles: true                  # or a list: [billing, orders, catalog]
```

A group of components that all reach each other is reported once, with the shortest cycle to break:

```text
src/billing/charge.ts:1: component dependency cycle among 3 components: billing, catalog, orders (shortest: billing -> orders -> billing) [cycle]
```

In diff mode a cycle is reported when any import inside it was added by the change.

### Policy examples

`check` judges only the dependencies the code has, so a prohibition that no code violates yet has no test: a later grant, a new `common` component or a wider `public` can undo it, and the check stays green until someone writes the forbidden import. `examples` pins such decisions in the policy:

```yaml
examples:
  - { from: src/web/page.ts, to: src/storage/db.ts, expect: rejected, because: web reads through the api }
  - { from: src/web/page.ts, to: src/billing/internal/ledger.ts, expect: rejected, rule: privacy }
  - { from: src/web/page.ts, to: src/billing/api/charge.ts, expect: allowed }
  - { from: src/domain/order.go, external: database/sql, expect: rejected }
  - { from: internal/api/site/access.go, symbol: example.com/app/ent.Client, expect: rejected, because: a handler takes a scoped client }
  - { from: internal/web/page.go, symbol: example.com/app/billing.Charge, defined_in: internal/billing/charge.go, expect: rejected, rule: symbol }
```

Each example is a proposed dependency, judged by every `check` as `easement propose` judges it, without any code that imports it: the paths need not exist, and only the path decides the component, instance and slice. `expect` is `allowed` or `rejected`; `rule` (`dependency`, `privacy`, `isolation`, or `external` for an `external` module) pins the rule that must reject it when the reason matters, and without it any rejection satisfies `rejected`. Examples say what the policy means, not how it is written, so the same policy restated with other grants keeps them passing.

An example with `symbol` in place of `to` or `external` is a use of a name by the file `from`, judged by the symbol rules as the scan judges a use, from the paths alone: the name need not exist, and a name the index has never seen is judged all the same. Write it as `forbid_symbol` writes a name, in full (`example.com/app/ent.Client`), and a member after its type (`ent.Client.Query`, `db::client::Client.query`): an item that forbids the type covers it, and `public_symbols` lets it through when the type is public. Without code, where the language of `from` joins modules as it joins a type and its member (`.` in Python, `::` in Rust), the name may be read either way, so an item that forbids either reading names it and `public_symbols` listing either lets it through. The top-level `forbid_symbol` with its `allow` and `allow_in` judges it, and the `forbid_symbol` of the component of `from`. `public_symbols` judges it only with `defined_in`, the file that defines the name: without code the policy cannot tell which component defines a name, so an example without `defined_in` passes as `allowed` whatever `public_symbols` say. `rule: symbol` pins the rule; an example has exactly one of `to`, `external` and `symbol`, and `defined_in` goes with `symbol` alone.

An example that gets another decision fails as `example` at its line in the file that writes it, with the decision the policy gives now and the example's `because`. A source, a target or a `defined_in` path that no component owns, `exclude` hiding it among the reasons, and a source `target_only` names cannot be judged, so the example fails rather than passing; a source no component owns is judged only on an `external` module the top-level `forbid_external` forbids it, or a name the top-level `forbid_symbol` forbids it. Like `unmatched`, `example` is about the config: `--diff` and `--scope` keep it, the baseline never accepts it, it cannot be suppressed or listed in `warn`. `extends` joins the examples, so a shared base policy ships its own. Cycles and reach chains need a graph an example does not give, so examples are of single dependencies and single uses of a name only.

### Warnings

```yaml
warn: [reach, metric]
```

The violations of the rules in `warn` do not fail the check, and the baseline does not record them. They are still reported: in the text under their own heading, in `--format json` as `warnings`, in SARIF with level `warning` and on GitHub as `::warning`; JUnit leaves them out. Use it to try a new rule on a codebase before it gates, or for debt the team tolerates for now. A config that `extends` another inherits its `warn`, and a `warn` of its own replaces it. A mistake in the config, `unmatched` or `example`, cannot be a warning; `unused-allowance`, an allowance kept a while on purpose, can.

### Suppressions

An exception for one import, in a comment of any language, always with a reason after `--`:

```ts
// easement:disable-next-line dependency -- legacy admin export, remove with #123
import { exportAll } from "../admin/export";
import { client } from "../billing/generated"; // easement:disable-line privacy -- generated client
```

The directive begins the first comment of its line, as the file's language writes one (`//` and `/*` in Go, TypeScript, Java, Kotlin, C#, Swift and Rust; `#` in Python and Ruby; all of `//`, `#`, `/*` and `<!--` in PHP; or a `*` line inside a `/* */` block comment), outside the strings that close on that line: a directive in a string literal, or quoted later in a comment as an example, is not a suppression. A string that runs over several lines is not told apart, so a line of it that looks like such a comment counts. A suppression without a reason does not suppress and fails as `suppression-reason`; one that names a rule that cannot be suppressed does not suppress either, and fails as `unused-suppression`. Each rule a directive names must match a violation on its line, or the directive fails as `unused-suppression` naming the rules that match none, so exceptions do not outlive the code they excused. Prefer the baseline for old debt; suppressions are for deliberate, reviewed exceptions.

A suppression that excuses something is reported, so that a violation silenced never reads as one fixed: the text lists each directive as `file:line [rules] reason` with the violations it excused under it, and the summary counts them as `N suppressed`; `--format json` gives `suppressions`, each with `file`, `line` (the directive), `target_line`, `rules`, `reason` and `excused` (the violations, shaped as `violations`); `--format github` a notice at the directive; `--format sarif` each excused violation as a result, at the level its rule has (`warning` for a rule in `warn`), with an `inSource` suppression and the reason as its justification, which Code Scanning shows as suppressed. JUnit leaves them out. An excused violation never fails and is not debt in the baseline. `--component` and `--scope` list a suppression when a violation it excused is in scope, and `--diff` when the change wrote its directive or a violation it excused belongs to the change.
