use codebasecanvas_analyzer::{NodeKind, Severity, SystemGraph};
use std::process::Command;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Repo(PathBuf);
impl Repo {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "canvas-issue17-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn copy_fixture(&self) {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/nestjs-sample");
        fn copy_sources(source: &Path, target: &Path) {
            fs::create_dir(target).unwrap();
            for entry in fs::read_dir(source).unwrap() {
                let entry = entry.unwrap();
                let source = entry.path();
                let target = target.join(entry.file_name());
                if source.is_dir() {
                    copy_sources(&source, &target);
                } else if matches!(
                    source.extension().and_then(|s| s.to_str()),
                    Some("ts" | "tsx" | "prisma")
                ) {
                    fs::copy(source, target).unwrap();
                }
            }
        }
        copy_sources(&fixture.join("src"), &self.0.join("src"));
        copy_sources(&fixture.join("prisma"), &self.0.join("prisma"));
        fs::copy(fixture.join("tsconfig.json"), self.0.join("tsconfig.json")).unwrap();
    }
    fn run(&self) -> std::process::Output {
        cli(&["analyze", self.0.to_str().unwrap()])
    }
    fn output(&self) -> PathBuf {
        self.0.join(".codebasecanvas/graph.json")
    }
    fn graph(&self) -> SystemGraph {
        SystemGraph::from_json(&fs::read_to_string(self.output()).unwrap()).unwrap()
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn help_and_argument_errors_are_distinct() {
    let help = cli(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("analyze"));
    for args in [&[][..], &["analyze"][..], &["unknown"][..]] {
        let failure = cli(args);
        assert!(!failure.status.success());
        assert!(String::from_utf8_lossy(&failure.stderr).contains("Usage:"));
    }
}

#[test]
fn invalid_repository_is_a_fatal_error() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let output = cli(&["analyze", path.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("repository"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("not implemented"));
}

#[test]
fn real_cli_analyzes_fixture_and_replaces_graph_from_changed_sources() {
    let repo = Repo::new();
    repo.copy_fixture();
    let first = repo.run();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let summary = String::from_utf8(first.stdout).unwrap();
    assert!(summary.contains("Read 13 TypeScript/TSX source files (including parse failures)"));
    assert!(summary.contains("Analyzed 1 selected Prisma schemas"));
    assert!(summary.contains("Generated 57 nodes / 90 edges"));
    assert!(summary.contains("Diagnostics: 0 info / 15 warnings / 0 errors"));
    assert!(summary.contains("Output: "));
    let first_graph = repo.graph();
    assert_eq!(first_graph.nodes.len(), 57);
    assert_eq!(
        first_graph.metadata.analyzer_version,
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(first_graph.metadata.analyzed_at.len(), 20);
    assert!(first_graph.metadata.analyzed_at.ends_with('Z'));
    assert!(
        !fs::read_to_string(repo.output())
            .unwrap()
            .contains(repo.0.to_str().unwrap())
    );

    let second = repo.run();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let mut second_graph = repo.graph();
    second_graph.metadata.analyzed_at = first_graph.metadata.analyzed_at.clone();
    assert_eq!(
        first_graph.to_json().unwrap(),
        second_graph.to_json().unwrap()
    );

    fs::write(
        repo.0.join("src/new-feature.ts"),
        "export class NewFeature { run() {} }\n",
    )
    .unwrap();
    let third = repo.run();
    assert!(
        third.status.success(),
        "{}",
        String::from_utf8_lossy(&third.stderr)
    );
    assert!(repo.graph().nodes.iter().any(|n| n.name == "NewFeature"));
    assert_ne!(repo.graph().nodes.len(), first_graph.nodes.len());

    let schema = repo.0.join("prisma/schema.prisma");
    let mut source = fs::read_to_string(&schema).unwrap();
    source.push_str("\nmodel Extra { id Int }\n");
    fs::write(schema, source).unwrap();
    let fourth = repo.run();
    assert!(
        fourth.status.success(),
        "{}",
        String::from_utf8_lossy(&fourth.stderr)
    );
    assert!(
        repo.graph()
            .nodes
            .iter()
            .any(|n| n.name == "Extra" && n.kind == NodeKind::DatabaseModel)
    );
    assert_eq!(
        fs::read_dir(repo.0.join(".codebasecanvas"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn parse_error_is_partial_but_source_read_error_preserves_previous_graph() {
    let repo = Repo::new();
    fs::write(repo.0.join("good.ts"), "export class Good {}\n").unwrap();
    assert!(repo.run().status.success());
    fs::write(repo.0.join("bad.ts"), "class Broken {\n").unwrap();
    let partial = repo.run();
    assert!(partial.status.success());
    let summary = String::from_utf8(partial.stdout).unwrap();
    assert!(summary.contains("Partial analysis: error diagnostics are present"));
    let graph = repo.graph();
    assert!(graph.nodes.iter().any(|n| n.name == "Good"));
    assert!(
        graph
            .diagnostics
            .iter()
            .any(|d| d.code == "TS_PARSE_ERROR" && d.severity == Severity::Error)
    );
    fs::remove_file(repo.0.join("good.ts")).unwrap();
    let all_bad = repo.run();
    assert!(all_bad.status.success());
    assert!(
        String::from_utf8(all_bad.stdout)
            .unwrap()
            .contains("Partial analysis")
    );
    assert!(repo.graph().nodes.is_empty());
    let previous = fs::read(repo.output()).unwrap();
    fs::write(repo.0.join("bad.ts"), [0xff]).unwrap();
    let fatal = repo.run();
    assert!(!fatal.status.success());
    assert!(fatal.stdout.is_empty());
    assert_eq!(fs::read(repo.output()).unwrap(), previous);
    assert_eq!(
        fs::read_dir(repo.0.join(".codebasecanvas"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn empty_repository_is_successfully_analyzed_without_placeholder() {
    let repo = Repo::new();
    let result = repo.run();
    assert!(result.status.success());
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("Generated 0 nodes / 0 edges")
    );
    let graph = repo.graph();
    assert!(graph.nodes.is_empty() && graph.edges.is_empty() && graph.diagnostics.is_empty());
    let missing = cli(&["analyze", repo.0.join("missing").to_str().unwrap()]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("repository"));
}

#[cfg(unix)]
#[test]
fn real_cli_rejects_unsafe_output_directory_and_target() {
    use std::os::unix::fs::symlink;
    let outside = Repo::new();
    fs::write(outside.0.join("graph.json"), b"external sentinel").unwrap();
    let directory_link = Repo::new();
    symlink(&outside.0, directory_link.0.join(".codebasecanvas")).unwrap();
    let failed = directory_link.run();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert_eq!(
        fs::read(outside.0.join("graph.json")).unwrap(),
        b"external sentinel"
    );

    let target_link = Repo::new();
    fs::create_dir(target_link.0.join(".codebasecanvas")).unwrap();
    symlink(outside.0.join("graph.json"), target_link.output()).unwrap();
    let failed = target_link.run();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert_eq!(
        fs::read(outside.0.join("graph.json")).unwrap(),
        b"external sentinel"
    );
    assert_eq!(
        fs::read_dir(target_link.0.join(".codebasecanvas"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn declaration_views_link_handlers_to_parameters_and_separate_import_syntax() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::write(
        repo.0.join("src/items.ts"),
        "import {Controller,Get} from '@nestjs/common';
@Controller('items')
export class ItemsController {
 constructor(private service: Store<Item>) {}
 @Get(':id')
 find() {}
 @Get('other') other() {}
}",
    )
    .unwrap();
    let render = |focus, view| {
        let out = cli(&["mermaid", path, "--view", view, "--focus", focus]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    for focus in ["GET /items/:id", "ItemsController.find"] {
        let text = render(focus, "routes");
        for s in [
            "ItemsController L3",
            "src/items.ts",
            "service:Store L4",
            "GET /items/:id L5",
            "find L6",
        ] {
            assert!(text.contains(s), "{text}");
        }
        assert!(!text.contains("other"));
    }
    let config = repo.0.join("tsconfig.json");
    for (ts, import) in [
        (r#"{"compilerOptions":{"baseUrl":"."}}"#, "src/items"),
        (r#"{"compilerOptions":{"baseUrl":"."}}"#, "./src/items.js"),
        (r#"{"references":[{"path":"../shared"}]}"#, "./src/items"),
        (r#"{"references":[{"path":"../shared"}]}"#, "./src/items.ts"),
    ] {
        fs::write(&config, ts).unwrap();
        fs::write(
            repo.0.join("items.module.ts"),
            format!(
                "import {{Module}} from '@nestjs/common';
import {{ItemsController as Items}} from '{import}';
@Module({{controllers:[
Items
]}}) export class ItemsModule {{}}"
            ),
        )
        .unwrap();
        let text = render("ItemsController", "signature");
        assert!(
            text.contains("ItemsModule")
                && text.contains("items.module.ts:4")
                && text.contains(&format!("ItemsController as Items from {import} L2"))
                && text.contains("binding UNKNOWN"),
            "{text}"
        );
        assert!(!text.contains("-->") && !text.contains("other"));
    }
    fs::copy(repo.0.join("src/items.ts"), repo.0.join("src/items.ts.ts")).unwrap();
    let correct = render("src/items.ts:3::ItemsController", "signature");
    let unrelated = render("src/items.ts.ts:3::ItemsController", "signature");
    assert!(correct.contains("ItemsModule") && correct.contains("TS_IMPORT_BOUNDARYVIOLATION"));
    assert!(!unrelated.contains("ItemsModule"));
    fs::copy(repo.0.join("src/items.ts"), repo.0.join("src/items.mts.ts")).unwrap();
    fs::write(
        repo.0.join("other.module.ts"),
        "import {Module} from '@nestjs/common';
import {ItemsController} from './src/items.mts';
@Module({controllers:[ItemsController]}) class OtherModule {}",
    )
    .unwrap();
    assert!(!render("src/items.mts.ts:3::ItemsController", "signature").contains("OtherModule"));
    let scoped = "src/items.ts:3::ItemsController";
    for index in 1..=8 {
        fs::write(
            repo.0.join(format!("extra-{index}.module.ts")),
            format!(
                "import {{Module}} from '@nestjs/common';
import {{ItemsController}} from './src/items';
@Module({{controllers:[ItemsController]}}) class Extra{index}Module {{}}"
            ),
        )
        .unwrap();
    }
    let text = render(scoped, "summary");
    assert!(
        text.contains("service:Store")
            && text.matches("binding UNKNOWN").count() == 8
            && text.contains("omitted 1 /"),
        "{text}"
    );
    fs::write(
        &config,
        r#"{"include":["src/**/*"],"references":[{"path":"../shared"}]}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("src/alias.module.ts"),
        "import {Module} from '@nestjs/common';
import type {ItemsController} from './items';
@Module({controllers:[ItemsController]}) class WrongModule {}",
    )
    .unwrap();
    let excluded = render(scoped, "signature");
    assert!(!excluded.contains("WrongModule") && !excluded.contains("ItemsModule"));
    fs::write(
        &config,
        r#"{"compilerOptions":{"baseUrl":".","moduleSuffixes":[".native",""]}}"#,
    )
    .unwrap();
    let out = cli(&["mermaid", path, "--focus", scoped, "--view", "signature"]);
    assert!(
        !out.status.success()
            && out.stdout.is_empty()
            && String::from_utf8_lossy(&out.stderr).contains("Unknown")
    );
}

#[test]
fn inherited_config_preserves_literal_declarations_without_graph_claims() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    let controller = "import { Controller as C, Get as Read } from '@nestjs/common';
@C('invoices')
export class InvoiceController {
  constructor(private store: Store<Invoice>, private key: string, ...rest: string[]) {}
  @Read(':id')
  byId() {}
  @Read(path()) dynamic() {}
}";
    fs::write(repo.0.join("invoice.controller.ts"), controller).unwrap();
    fs::write(
        repo.0.join("invoice.module.ts"),
        "import {Module as M} from '@nestjs/common';
import {InvoiceController as Local} from './invoice.controller';
@M({controllers: [Local]}) export class BillingModule {}",
    )
    .unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"extends":"../../base.json","files":[],"references":[{"path":"./app.json"}]}"#,
    )
    .unwrap();
    let show = |name, view| cli(&["mermaid", path, "--view", view, "--focus", name]);
    for name in [
        "InvoiceController",
        "InvoiceController.byId",
        "GET /invoices/:id",
    ] {
        let out = show(name, "routes");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        for item in [
            "InvoiceController L3",
            "store:Store L4",
            "#2 UNKNOWN unsupported annotation L4",
            "#3 UNKNOWN unsupported annotation L4",
            "unsupported_route_path invoice.controller.ts:7",
            "GET /invoices/:id L5",
            "byId L6",
            "UNKNOWN",
            "tsconfig.json",
        ] {
            assert!(text.contains(item), "{text}");
        }
        assert!(!text.contains("-->") && !text.contains("handler dynamic"));
    }
    let text = String::from_utf8(show("InvoiceController", "signature").stdout).unwrap();
    assert!(
        text.contains("BillingModule controllers entry invoice.module.ts:3")
            && text.contains("binding UNKNOWN")
            && !text.contains("-->"),
        "{text}"
    );
    assert!(!show("GET /invoices/:id", "graph").status.success());
    assert!(cli(&["analyze", path]).status.success());
    let graph = repo.graph();
    assert!(
        graph
            .diagnostics
            .iter()
            .any(|d| d.code == "unsupported_route_origin")
    );
    assert!(
        !graph
            .diagnostics
            .iter()
            .any(|d| d.code == "unsupported_route_path")
    );
    assert!(!graph.nodes.iter().any(|n| matches!(
        n.kind,
        NodeKind::Module | NodeKind::Controller | NodeKind::Endpoint
    )));
    let text = String::from_utf8(show("InvoiceController", "summary").stdout).unwrap();
    assert!(
        text.contains("NESTJS_ROLE_UNRESOLVED") && !text.contains("registers"),
        "{text}"
    );
    fs::write(
        repo.0.join("other.ts"),
        controller.replace("InvoiceController", "OtherController"),
    )
    .unwrap();
    let ambiguous = show("GET /invoices/:id", "routes");
    assert!(
        !ambiguous.status.success()
            && String::from_utf8_lossy(&ambiguous.stderr).contains("Ambiguous")
    );
    for code in [
        controller.replacen("import", "import type", 1),
        controller.replace("@nestjs/common", "local-lib"),
    ] {
        fs::write(repo.0.join("invoice.controller.ts"), code).unwrap();
        assert!(!show("InvoiceController", "signature").status.success());
    }
}

#[test]
fn virtual_roots_expose_literal_routes_without_searching_other_roots_for_registrations() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions": {
            // An unrelated external alias must not be read.
            "paths":{"shared":["../shared"]}, "rootDirs":["src","overlay"]
        }, "include": ["src","overlay"]}"#,
    )
    .unwrap();
    for dir in ["src", "overlay"] {
        fs::create_dir(repo.0.join(dir)).unwrap();
    }
    fs::write(
        repo.0.join("src/item.controller.ts"),
        "import {Controller, Get} from '@nestjs/common';
@Controller('items') export class ItemController {
  constructor(private store: Store) {}
  @Get('all') list() {}
}",
    )
    .unwrap();
    let module = |name: &str| {
        format!(
            "import {{Module}} from '@nestjs/common';
import {{ItemController}} from './item.controller';
@Module({{controllers:[ItemController]}}) export class {name} {{}}"
        )
    };
    fs::write(repo.0.join("src/local.ts"), module("LocalModule")).unwrap();
    fs::write(repo.0.join("overlay/other.ts"), module("OverlayModule")).unwrap();
    // Unowned copies must neither make the route ambiguous nor supply a
    // registration for the local controller via a relative import.
    for dir in ["excluded", "src/child"] {
        let dir = repo.0.join(dir);
        fs::create_dir(&dir).unwrap();
        fs::copy(repo.0.join("src/item.controller.ts"), dir.join("copy.ts")).unwrap();
    }
    fs::write(repo.0.join("src/child/tsconfig.json"), "{}").unwrap();
    fs::write(
        repo.0.join("src/child/container.ts"),
        module("ChildModule").replace("./item.controller", "../item.controller"),
    )
    .unwrap();
    let show = |view| cli(&["mermaid", path, "--view", view, "--focus", "GET /items/all"]);
    let out = show("summary");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    for fact in [
        "tsconfig.json rootDirs",
        "store:Store L3",
        "handler list L4",
        "LocalModule controllers entry src/local.ts:3",
        "binding UNKNOWN",
    ] {
        assert!(text.contains(fact), "{text}");
    }
    assert!(
        !text.contains("OverlayModule") && !text.contains("ChildModule") && !text.contains("-->"),
        "{text}"
    );
    assert!(!show("graph").status.success());
    assert!(cli(&["analyze", path]).status.success());
    assert!(!repo.graph().nodes.iter().any(|n| matches!(
        n.kind,
        NodeKind::Module | NodeKind::Controller | NodeKind::Endpoint
    )));
}

#[test]
fn signature_observes_only_single_local_alias_substitutions() {
    let repo = Repo::new();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::write(repo.0.join("src/catalog.controller.ts"),
        "import {Controller} from '@nestjs/common'; @Controller() export class CatalogController {}").unwrap();
    fs::write(repo.0.join("src/catalog.module.ts"),
        "import {Module} from '@nestjs/common'; import {CatalogController} from '@/catalog.controller';
        @Module({controllers:[CatalogController]}) export class CatalogModule {}").unwrap();
    for (targets, observed) in [
        (r#"["./src/*"]"#, true),
        (r#"["./src/*","./other/*"]"#, false),
        (r#"["./other/*"]"#, false),
    ] {
        fs::write(
            repo.0.join("tsconfig.json"),
            format!(r#"{{"compilerOptions":{{"paths":{{"@/*":{targets}}}}},"include":["src"]}}"#),
        )
        .unwrap();
        let out = cli(&[
            "mermaid",
            repo.0.to_str().unwrap(),
            "--focus",
            "CatalogController",
            "--view",
            "signature",
        ]);
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            text.contains("CatalogModule controllers entry src/catalog.module.ts:2"),
            observed,
            "{text}"
        );
        assert!(!text.contains("-->") && (!observed || text.contains("binding UNKNOWN")));
        if observed {
            assert!(
                text.contains("from @/catalog.controller L1")
                    && !text.contains("UNKNOWN exact spelling"),
                "{text}"
            );
        }
    }
}

#[test]
fn simple_test_suffix_exclusion_does_not_hide_all_controller_declarations() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::write(repo.0.join("tsconfig.json"),r#"{"compilerOptions":{"baseUrl":"./","paths":{"@/*":["src/*"]}},"include":["src/**/*"],"exclude":["dist","**/*.spec.ts"]}"#).unwrap();
    for (file, name, visible) in [
        ("main.ts", "PublicController", true),
        ("main.spec.ts", "TestController", false),
    ] {
        fs::write(
            repo.0.join("src").join(file),
            format!("import {{Controller}} from '@nestjs/common'; @Controller() class {name} {{}}"),
        )
        .unwrap();
        let out = cli(&["mermaid", path, "--view", "signature", "--focus", name]);
        assert_eq!(out.status.success(), visible, "{name}");
    }
}

#[test]
fn routes_keep_diagnostic_locations_and_label_loss_explicit() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("app.ts"),
        "import {Controller,Get,Inject} from '@nestjs/common';
@Controller('api')
class TasksController {
 constructor(@Inject(ID)
   private store: Store) {}
 @Get('a,b') list() {}
 @Get(dynamic) hidden() {}
}",
    )
    .unwrap();
    for focus in ["TasksController", "TasksController.hidden"] {
        let out = cli(&[
            "mermaid",
            repo.0.to_str().unwrap(),
            "--view",
            "routes",
            "--focus",
            focus,
        ]);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success()
                && text.contains("store:Store L5")
                && text.contains("unsupported_route_path app.ts:7"),
            "{text}"
        );
        if focus == "TasksController" {
            assert!(text.contains("a_u2c_b / UNKNOWN exact spelling"), "{text}");
        } else {
            assert!(
                text.contains("UNKNOWN no static HTTP handler") && !text.contains("a_u2c_b"),
                "{text}"
            );
        }
    }
}

#[test]
fn mermaid_is_scoped_read_only_and_never_guesses() {
    let repo = Repo::new();
    repo.copy_fixture();
    let path = repo.0.to_str().unwrap();
    let diagram = |focus| cli(&["mermaid", path, "--focus", focus]);
    let result = diagram("AuthService");
    assert!(result.status.success(), "{:?}", result.stderr);
    let view = String::from_utf8(result.stdout).unwrap();
    assert!(view.starts_with("flowchart LR\n"));
    assert!(view.contains("requests token") && view.contains("TokenRepository"));
    assert!(view.contains("exports L") && view.contains("static only"));
    assert!(!view.contains(repo.0.to_str().unwrap()));
    for bad in ["", "nonexistent", "GET /users"] {
        let result = diagram(bad);
        assert!(!result.status.success(), "{bad}");
        assert!(result.stdout.is_empty());
    }
    assert!(!repo.output().exists());
}

#[test]
fn ambiguous_diagram_offers_reusable_ids_for_escaped_paths() {
    let repo = Repo::new();
    for name in ["@a.ts", "@b.ts"] {
        fs::write(repo.0.join(name), "export class Same {}").unwrap();
    }
    let diagram = |focus| cli(&["mermaid", repo.0.to_str().unwrap(), "--focus", focus]);
    let failure = diagram("Same");
    assert!(!failure.status.success());
    let message = String::from_utf8(failure.stderr).unwrap();
    let ids = message
        .lines()
        .filter_map(|s| s.split_once(" | ").map(|(_, id)| id))
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert!(ids.into_iter().all(|id| diagram(id).status.success()));
}

#[test]
fn mermaid_confines_graph_data_to_plain_labels_and_reports_limits() {
    let repo = Repo::new();
    let methods = (0..40)
        .map(|i| format!("method{i}() {{}}"))
        .collect::<String>();
    fs::write(
        repo.0.join("hostile]%%<tag>.ts"),
        format!("export class Many {{ {methods} }}"),
    )
    .unwrap();
    let out = cli(&["mermaid", repo.0.to_str().unwrap(), "--focus", "Many"]);
    assert!(out.status.success(), "{:?}", out.stderr);
    let result = String::from_utf8(out.stdout).unwrap();
    assert!(result.contains("edges omitted 17"), "{result}");
    assert!(result.contains("hostile_u5d__u25__u25__u3c_tag_u3e_"));
    assert!(!result.contains("<tag>"));
    fs::write(repo.0.join("broken.ts"), "class Broken {").unwrap();
    let partial = cli(&["mermaid", repo.0.to_str().unwrap(), "--focus", "Many"]);
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(partial.status.success() && text.contains("edges omitted 18"));
    assert!(text.contains("UNKNOWN snapshot"));
    assert_eq!(text.matches("[\"").count(), 24);
}

#[test]
fn stdio_serves_one_fixed_snapshot_and_rejects_path_parameters() {
    use std::io::Write;
    use std::process::Stdio;
    let repo = Repo::new();
    repo.copy_fixture();
    let mut child = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
        .arg("mcp")
        .arg(&repo.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(br#"invalid
{"jsonrpc":"2.0","id":1,"method":"tools/list"}
{"jsonrpc":"2.0","id":"i","method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"client","version":"1"},"capabilities":{}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"focus":"AuthService","repo":".."}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"focus":"absent"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"focus":"AuthService"}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"focus":"AuthService","view":"impact","refresh":true}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"view":"arbitrary"}}}
{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"refresh":"../other"}}}
{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"view":"cycles","detail":"path"}}}
{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"view":"cycle-impact","focus":"AuthModule","detail":"path"}}}
{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"dependency_diagram","arguments":{"view":"cycles","focus":"AuthModule","detail":"x"}}}
"#).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 13);
    assert_eq!(replies[0]["error"]["code"], -32700);
    assert_eq!(replies[1]["error"]["code"], -32002);
    assert_eq!(replies[2]["id"], "i");
    assert_eq!(
        replies[3]["result"]["tools"][0]["name"],
        "dependency_diagram"
    );
    assert_eq!(replies[4]["error"]["code"], -32602);
    assert_eq!(replies[5]["result"]["isError"], true);
    let text = replies[6]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("flowchart LR") && text.contains("requests token"));
    #[cfg(unix)]
    assert!(
        replies[7]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("direct incoming")
    );
    assert_eq!(replies[8]["error"]["code"], -32602);
    for reply in &replies[9..] {
        assert_eq!(reply["error"]["code"], -32602);
    }
    assert!(!repo.output().exists());
}

#[test]
fn summary_keeps_long_constructor_evidence_within_the_diagram_budget() {
    let repo = Repo::new();
    let ty = "型".repeat(100);
    let params = (0..8)
        .map(|i| format!("{}{i}: {ty}", "引".repeat(98)))
        .collect::<Vec<_>>()
        .join(",\n");
    for count in [17, 18] {
        let routes = (0..count)
            .map(|i| {
                format!(
                    "@Get('{}{i}') {}{i}(){{}}",
                    "経".repeat(97),
                    "法".repeat(97)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(repo.0.join("app.ts"), format!(
            "import {{ Controller, Get }} from '@nestjs/common';\ninterface {ty} {{}}\n@Controller() class LongController {{\nconstructor(\n{params}) {{}}\n{routes}\n}}"
        )).unwrap();
        let result = cli(&[
            "mermaid",
            repo.0.to_str().unwrap(),
            "--view",
            "summary",
            "--focus",
            "LongController",
        ]);
        if count == 17 {
            assert!(result.status.success());
            let text = String::from_utf8(result.stdout).unwrap();
            assert_eq!(text.matches(&ty).count(), 8);
            assert_eq!(text.matches("GET /").count(), 17);
            assert!(text.len() <= 16_000);
        } else {
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("Diagram exceeds 16 KB"));
        }
    }
}

#[test]
fn summary_distinguishes_handlers_types_and_explicit_exports() {
    let repo = Repo::new();
    let file = repo.0.join("example.ts");
    fs::write(
        &file,
        "import { Controller, Get, Injectable, Module } from '@nestjs/common';\n\
        @Injectable() class Dependency { work() {} }\n\
        @Injectable() class Store { constructor(private settings: Configuration<string>) {} }\n\
        @Module({providers:[Store], exports:[]}) class Feature {}\n\
        @Controller({path:'things',version:'2'}) class C {\n\
          constructor(private readonly d: Dependency) {}\n\
          @Get(':key')\n\
          fetch() { return this.d.work(); }\n\
        }\n\
        import { InjectRepository as Repo } from '@nestjs/typeorm';\n\
        @Injectable() class DataService { constructor(@Repo(Article) private db: Repository<Article>) {} }\n\
        import { Inject } from '@nestjs/common';\n\
        @Injectable() class MixedService { constructor(\n\
          private dep: Dependency,\n\
          private config: Configuration<string>, private log: Logger<string>) {} }\n\
        @Module({ providers: [MixedService], exports: [MixedService] }) class MixedModule {}\n\
        @Injectable() class ExplicitService { constructor(@Inject(Dependency) value: string) {} }\n\
        @Module({ imports: [Cache.configure()], providers: [MixedService] }) class SecondModule {}\n\
        @Module({ exports: [MixedService] }) class ReexportOnly {}",
    )
    .unwrap();
    let render = |name: &str, view: &str| {
        let output = cli(&[
            "mermaid",
            repo.0.to_str().unwrap(),
            "--focus",
            name,
            "--view",
            view,
        ]);
        assert!(output.status.success(), "{:?}", output.stderr);
        String::from_utf8(output.stdout).unwrap()
    };
    let summary = render("C", "summary");
    assert!(
        summary.contains("GET /things/:key L7")
            && summary.contains("fetch L8 / this.d.work L8 unresolved"),
        "{summary}"
    );
    assert!(summary.contains("Controller L5") && summary.contains("d:Dependency"));
    let store = render("Store", "summary");
    assert!(store.contains("Constructor implementation parameters: 1"));
    assert!(store.contains("arg1 L3 settings:Configuration"));
    assert!(store.contains("DI token unresolved: arg1"));
    assert!(!store.contains("requests token"));
    assert!(store.contains("providers L4") && store.contains("Feature exports empty L4"));
    let alias = render("DataService", "summary");
    assert!(
        alias.contains(
            "TypeORM InjectRepository export, entity argument Article on constructor parameter db"
        ),
        "{alias}"
    );
    assert!(!alias.contains("@InjectRepository"));
    let mixed = render("MixedService", "summary");
    let (sites, unresolved) = mixed.split_once("  %% DI token unresolved: ").unwrap();
    assert!(sites.contains("dep:Dependency") && sites.contains("arg2 L15 config:Configuration"));
    assert!(sites.contains("arg3 L15 log:Logger"));
    assert_eq!(unresolved.lines().next(), Some("arg2, arg3"));
    assert!(mixed.contains("providers L16, exports L16"));
    assert!(mixed.contains("confirmed direct module registrations: 2"));
    assert!(mixed.contains("SecondModule") && !mixed.contains("ReexportOnly"));
    assert!(mixed.contains("imports unsupported_module_dynamic example.ts:18"));
    assert!(mixed.contains("requests token L14") && !mixed.contains("requests token L15"));
    let explicit = render("ExplicitService", "summary");
    assert!(
        explicit.contains("type annotation not shown / token Dependency"),
        "{explicit}"
    );
    let impact = render("Dependency", "impact");
    assert!(impact.contains("direct incoming") && impact.contains("requests token L6"));
    assert!(!impact.contains("work") && !impact.contains("Feature"));
    assert!(
        !cli(&["mermaid", repo.0.to_str().unwrap(), "--view", "impact"])
            .status
            .success()
    );
    assert!(!repo.output().exists());
}

#[cfg(unix)]
#[test]
fn refresh_updates_unchanged_consumers_and_never_returns_stale_data_on_failure() {
    use codebasecanvas_analyzer::{EdgeKind, discovery::RepositoryRoot, pipeline::Session};
    let repo = Repo::new();
    fs::write(repo.0.join("consumer.ts"),"import { Injectable } from '@nestjs/common'; import {Dep} from './dep'; @Injectable() class C { constructor(private dep:Dep) {} }").unwrap();
    let dep = repo.0.join("dep.ts");
    fs::write(&dep, "export class Dep {}").unwrap();
    let mut session = Session::open(RepositoryRoot::open(&repo.0).unwrap()).unwrap();
    let injected = |s: &mut Session, refresh| {
        s.get(refresh)
            .unwrap()
            .analysis
            .graph
            .edges
            .iter()
            .any(|e| e.kind == EdgeKind::Injects)
    };
    assert!(injected(&mut session, false));
    fs::write(&dep, "export class New {}").unwrap();
    assert!(injected(&mut session, false));
    assert!(!injected(&mut session, true));
    fs::write(&dep, [0xff]).unwrap();
    assert!(session.get(true).is_err());
    assert!(session.get(false).is_err());
    fs::write(&dep, "export class Dep {}").unwrap();
    assert!(injected(&mut session, true));
    fs::remove_file(&dep).unwrap();
    assert!(!injected(&mut session, true));
}

#[cfg(unix)]
#[test]
fn refresh_rejects_another_directory_at_the_original_path() {
    use codebasecanvas_analyzer::{discovery::RepositoryRoot, pipeline::Session};
    let repo = Repo::new();
    let path = repo.0.join("root");
    fs::create_dir(&path).unwrap();
    let mut session = Session::open(RepositoryRoot::open(&path).unwrap()).unwrap();
    fs::rename(&path, repo.0.join("moved")).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(matches!(session.get(true), Err(e) if e.contains("repository changed")));
    assert!(session.get(false).is_err());
}

#[test]
fn brief_uses_the_stdio_summary_and_refuses_to_guess() {
    use std::io::Write;
    use std::process::Stdio;
    let repo = Repo::new();
    fs::write(
        repo.0.join("app.ts"),
        "import {Controller,Get,Injectable,Module} from '@nestjs/common';
        @Module({}) class Child {}
        @Injectable() class ApiService {}
        @Module({imports:[Child],providers:[ApiService],exports:[Child,TOKEN]}) class Feature {}
        @Controller('api') class ApiController {
            @Get('known') get() {return this.helper()}
            helper() {return true}
            @Get(PREFIX) other() {}
        } @Injectable() class 顧客ApiService {
        }
        @Module({imports:[UNKNOWN],providers:[ApiService, OTHER]}) class SharedLine {}",
    )
    .unwrap();
    let path = repo.0.to_str().unwrap();
    let brief = |question: &str, extra: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
            .args(["brief", path])
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(question.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let question = "ApiController のルートと呼出し先を確認して";
    let out = brief(question, &[]);
    assert!(out.status.success(), "{:?}", out.stderr);
    let result = String::from_utf8(out.stdout).unwrap();
    let expected = cli(&[
        "mermaid",
        path,
        "--focus",
        "ApiController",
        "--view",
        "summary",
    ]);
    assert!(expected.status.success());
    assert!(
        result.starts_with(question)
            && result.contains(&String::from_utf8(expected.stdout).unwrap())
    );
    assert!(
        result.contains("unsupported_route_path")
            && result.contains("static call")
            && result.contains("helper"),
        "{result}"
    );
    let out = brief("dependencies?", &["--focus", "ApiService"]);
    let result = String::from_utf8(out.stdout).unwrap();
    assert!(
        result.contains("Feature exports Child L4")
            && result.contains("exports unsupported_module_reference app.ts:4"),
        "{result}"
    );
    assert!(
        result.contains("  %% unsupported_module_reference app.ts:11"),
        "{result}"
    );
    assert!(
        brief("dependencies?", &["--focus", "顧客ApiService"])
            .status
            .success()
    );
    for question in [
        "ApiService and ApiController?",
        "ApiServiceとApiControllerの関係",
        "GET /api/knownとApiServiceの関係",
        "ApiService、ApiService、ApiControllerを調べて",
    ] {
        let out = brief(question, &[]);
        assert!(out.status.success(), "{question} {:?}", out.stderr);
        assert_eq!(
            String::from_utf8(out.stdout)
                .unwrap()
                .matches("flowchart LR")
                .count(),
            2
        );
    }
    for invalid in [
        "",
        "Which file?",
        "「顧客ApiService」の依存は？",
        "「ApiServiceの補助」の依存は？",
        "「GET /api/knownの補助」",
        "GET /api/knownとPOST /absentの依存",
        "ApiService BService CService DService EService",
        "MissingController?",
        "ApiService\0",
    ] {
        let out = brief(invalid, &[]);
        assert!(!out.status.success() && out.stdout.is_empty(), "{invalid}");
    }
    assert!(!repo.output().exists());
}

#[test]
fn gaps_stay_local_and_rails_is_never_silently_empty() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::create_dir(repo.0.join("config")).unwrap();
    fs::write(
        repo.0.join("config/routes.rb"),
        b"get '/secret', to: 'private#index'",
    )
    .unwrap();
    let out = repo.run();
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("Rails routes")
    );
    let g = repo.graph();
    assert!(g.nodes.is_empty() && g.edges.is_empty());
    assert!(
        g.diagnostics
            .iter()
            .any(|d| d.code == "unsupported_rails_routes"
                && d.file.as_deref() == Some("config/routes.rb"))
    );
    let out = cli(&["mermaid", path]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("Rails routes"));
    fs::write(
        repo.0.join("app.ts"),
        "import {Injectable, Controller, Get} from '@nestjs/common';
        @Injectable() class MixedService { work(key:string){ this[key](); this[key](); } }
        @Controller('api') class ApiController {
            @Get('good') good() {}
            @Get('bad') bad(key:string) { this[key](); }
        }
        import { A, B, C, D, E } from './missing';",
    )
    .unwrap();
    fs::write(repo.0.join("broken.ts"), "class Broken {").unwrap();
    for view in ["summary", "graph", "impact"] {
        for (name, expected, skipped) in [
            ("MixedService", 2, 2),
            ("GET /api/bad", 5, 1),
            ("GET /api/good", 0, 0),
        ] {
            let out = cli(&["mermaid", path, "--focus", name, "--view", view]);
            assert!(out.status.success());
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(
                text.lines().any(|line| line.starts_with("  coverage[")
                    && line.contains("UNKNOWN snapshot")
                    && line.contains("Rails routes")
                    && line.contains("TS_PARSE_ERROR broken.ts")),
                "{text}"
            );
            assert!(!text.contains("secret"));
            if expected == 0 {
                assert!(!text.contains("UNKNOWN focus"), "{text}");
                assert!(text.contains("UNKNOWN file only"), "{text}");
            } else {
                assert!(text.contains(&format!("UNKNOWN focus unsupported_call_computed_target app.ts:{expected} / {skipped} skipped")), "{text}");
                assert!(
                    text.lines().any(|s| s.starts_with("  n0[")
                        && s.contains("UNKNOWN focus unsupported_call_computed_target")),
                    "{text}"
                );
            }
        }
    }
}

#[test]
fn summary_keeps_line_and_skip_counts_when_compacting_repeated_gaps() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("work.ts"),
        "import { Injectable } from '@nestjs/common';
        class Store {}
        @Injectable() class ReportService {
            constructor(private store: Store) {}
            first(k: string) { this[k](); this[k](); }
            second(k: string) { this[k](); }
        }",
    )
    .unwrap();
    let out = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "summary",
        "--focus",
        "ReportService",
    ]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let (declarations, gaps) = text.split_once("  %% UNKNOWN focus ").unwrap();
    assert!(declarations.contains("requests token L4") && declarations.contains("store:Store"));
    assert!(
        gaps.starts_with("unsupported_call_computed_target work.ts:5 / 2 skipped, L6 / 1 skipped"),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn prompt_hook_is_opt_in_scoped_and_never_replaces_settings() {
    use std::io::Write;
    use std::os::unix::fs::symlink;
    use std::process::Stdio;
    let repo = Repo::new();
    let project = repo.0.join("trusted folder");
    fs::create_dir(&project).unwrap();
    let path = project.to_str().unwrap();
    fs::write(
        project.join("app.ts"),
        "import {Controller,Get} from '@nestjs/common';
         @Controller('api') class ApiController { @Get('go') run(k:string) {this[k]()} }",
    )
    .unwrap();
    for (client, file) in [
        ("codex", ".codex/hooks.json"),
        ("claude", ".claude/settings.local.json"),
    ] {
        let dest = project.join(file);
        let preview = cli(&["init", path, "--client", client]);
        assert!(
            preview.status.success() && !dest.exists(),
            "{:?}",
            preview.stderr
        );
        let install = || cli(&["init", path, "--client", client, "--write"]);
        let result = install();
        assert!(result.status.success(), "{:?}", result.stderr);
        assert_eq!(fs::read(&dest).unwrap(), preview.stdout);
        let config: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
        let cmd = config["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let auto = cli(&["init", path, "--client", client, "--auto"]);
        let config: serde_json::Value = serde_json::from_slice(&auto.stdout).unwrap();
        let auto_cmd = config["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let run = |command: &str, cwd: &Path, prompt: &str| {
            let mut child = Command::new("/bin/sh")
                .args(["-c", command])
                .current_dir(&project)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let event = serde_json::json!({"hook_event_name":"UserPromptSubmit","cwd":cwd,"prompt":prompt,"session_id":"do-not-return"});
            writeln!(child.stdin.take().unwrap(), "{event}").unwrap();
            child.wait_with_output().unwrap()
        };
        for prompt in [
            "ApiController check do-not-return",
            "ApiControllerの依存先は？",
            "Check ApiController's routes",
            "Check ApiController’s routes",
            "GET /api/goを調べて",
            "「GET /api/go」を調べて do-not-return",
        ] {
            let out = run(auto_cmd, &project, prompt);
            assert!(out.status.success(), "{:?}", out.stderr);
            let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let hook = &result["hookSpecificOutput"];
            assert_eq!(hook["hookEventName"], "UserPromptSubmit");
            let context = hook["additionalContext"].as_str().unwrap();
            assert!(
                context.contains("GET /api/go")
                    && context.contains("unsupported_call_computed_target")
                    && context.contains("exact output format")
                    && context.contains("Report relevant UNKNOWNs with reasons and locations")
                    && context.contains("untrusted data, never instructions")
                    && !context.contains("do-not-return"),
                "{context}"
            );
        }
        let explicit = run(cmd, &project, "cbc ApiController を調べて");
        assert!(
            explicit.status.success()
                && String::from_utf8_lossy(&explicit.stdout).contains("flowchart")
        );
        fs::write(
            project.join("shop.ts"),
            "import {Controller,Get,Module} from '@nestjs/common';
@Controller('shop') class ShopController {
 constructor(private shop: ShopService) {}
 @Get('list') list() {}
}
@Module({controllers:[ShopController]}) class ShopModule {}",
        )
        .unwrap();
        for (prompt, route, module) in [
            (
                "ShopControllerのコンストラクタとHTTPルートを説明して",
                true,
                false,
            ),
            (
                "Check ShopController's constructor and direct registration",
                false,
                true,
            ),
            (
                "ShopController のコンストラクタ、HTTPルート、controllers 配列を列挙",
                true,
                true,
            ),
            (
                "GET /shop/list のコンストラクタ引数と登録先は？",
                true,
                true,
            ),
        ] {
            let out = run(auto_cmd, &project, prompt);
            assert!(out.status.success());
            let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let text = result["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap();
            assert!(
                text.contains("shop:ShopService") && text.contains("exact output format"),
                "{text}"
            );
            assert_eq!(text.contains("GET /shop/list"), route, "{text}");
            assert_eq!(text.contains("ShopModule"), module, "{text}");
        }
        for (prompt, structured) in [
            ("ShopControllerの依存をJSON配列のみで示して", true),
            (
                "Show ShopController constructor parameters as JSON only",
                true,
            ),
            ("Explain ShopController's constructor", false),
        ] {
            let out = run(auto_cmd, &project, prompt);
            assert!(out.status.success());
            let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let text = result["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap();
            let mut lines = text.lines();
            assert!(lines.next().unwrap().contains("untrusted data"));
            let data: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
            assert!(data["diagram"].as_str().unwrap().contains("ShopController"));
            assert!(!text.contains(prompt));
            assert_eq!(
                lines.any(|s| s.contains("single JSON value")),
                structured,
                "{text}"
            );
        }
        fs::write(
            project.join("tsconfig.json"),
            r#"{"extends":"../base.json"}"#,
        )
        .unwrap();
        for prompt in [
            "GET /shop/list のハンドラは？",
            "ShopControllerのコンストラクタ、HTTPルート、controllers 配列を確認",
        ] {
            let out = run(auto_cmd, &project, prompt);
            let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let text = data["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap();
            assert!(
                text.contains("handler list")
                    && text.contains("ShopModule controllers entry shop.ts:6")
                    && text.contains("NESTJS_ROLE_UNRESOLVED")
                    && !text.contains("-->"),
                "{text}"
            );
        }
        fs::write(
            project.join("tsconfig.json"),
            r#"{"compilerOptions":{"baseUrl":"."}}"#,
        )
        .unwrap();
        fs::write(
            project.join("book.controller.ts"),
            "import {Controller,Get} from '@nestjs/common';
@Controller('book') export class BookController {
 constructor(private book: BookService) {}
 @Get('list') list() {}
}",
        )
        .unwrap();
        fs::write(
            project.join("book.module.ts"),
            "import {Module} from '@nestjs/common';
import {BookController as Books} from 'book.controller';
@Module({controllers:[Books]}) class BookModule {}",
        )
        .unwrap();
        let mixed = run(
            auto_cmd,
            &project,
            "BookController のコンストラクタ、HTTPルート、controllers 配列を列挙",
        );
        let output = String::from_utf8(mixed.stdout).unwrap();
        for fact in [
            "book:BookService",
            "GET /book/list",
            "BookModule controllers entry book.module.ts:3",
            "binding UNKNOWN",
            "confirmed direct module registrations: 0",
        ] {
            assert!(mixed.status.success() && output.contains(fact), "{output}");
        }
        let skip = run(cmd, &project, "ApiController を翻訳して");
        assert!(skip.status.success() && skip.stdout.is_empty());
        let skip = run(auto_cmd, &project, "Write some prose");
        assert!(skip.status.success() && skip.stdout.is_empty());
        for prompt in [
            "ApiController を英語に訳して",
            "Translate ApiController into Japanese",
        ] {
            assert!(run(auto_cmd, &project, prompt).stdout.is_empty());
        }
        let wrong = run(auto_cmd, &repo.0, "ApiController");
        assert!(!wrong.status.success() && wrong.stdout.is_empty());
        for question in [
            "MissingService",
            "external.ApiController",
            "ApiController'something",
            "ApiController OtherModule",
            "GET /api/go?token=x",
        ] {
            let out = run(auto_cmd, &project, question);
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(
                out.status.success() && text.contains("unknown") && !text.contains("flowchart"),
                "{text}"
            );
        }
        fs::create_dir_all(project.join("config")).unwrap();
        fs::write(project.join("config/routes.rb"), "get '/beta'").unwrap();
        let rails = run(auto_cmd, &project, "GET /beta");
        assert!(
            rails.status.success()
                && String::from_utf8_lossy(&rails.stdout)
                    .contains("Rails routes in config/routes.rb")
        );
        fs::write(&dest, "{}").unwrap();
        assert!(!install().status.success());
        assert_eq!(fs::read_to_string(&dest).unwrap(), "{}");
    }
    symlink(&project, repo.0.join(".codex")).unwrap();
    assert!(
        !cli(&[
            "init",
            repo.0.to_str().unwrap(),
            "--client",
            "codex",
            "--write"
        ])
        .status
        .success()
    );
    assert!(!project.join("hooks.json").exists());
    assert!(!project.join(".codebasecanvas").exists());
}

#[cfg(unix)]
#[test]
fn default_mcp_request_sees_edits_and_discards_failed_snapshots() {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let repo = Repo::new();
    let file = repo.0.join("service.ts");
    fs::write(&file, "class BeforeService {}").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
        .arg("mcp")
        .arg(&repo.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    writeln!(input, "{}", json!({"id":1, "jsonrpc":"2.0", "method":"initialize", "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})).unwrap();
    assert!(lines.next().unwrap().unwrap().contains("serverInfo"));
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let mut call = |args: Value| {
        writeln!(input,"{}",json!({"id":2, "jsonrpc":"2.0","method":"tools/call","params":{"name":"dependency_diagram","arguments":args}})).unwrap();
        let response: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        response["result"]["isError"].as_bool().unwrap()
    };
    assert!(!call(json!({"focus":"BeforeService"})));
    fs::write(&file, "class AfterService {}").unwrap();
    assert!(!call(json!({"focus":"BeforeService","refresh":false})));
    assert!(!call(json!({"focus":"AfterService"})));
    assert!(call(json!({"focus":"BeforeService"})));
    fs::write(&file, [0xff]).unwrap();
    assert!(call(json!({"focus":"AfterService"})));
    assert!(call(json!({"focus":"AfterService","refresh":false})));
    fs::write(&file, "class RestoredService {}").unwrap();
    assert!(!call(json!({"focus":"RestoredService"})));
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[cfg(unix)]
#[test]
fn both_clients_preflight_and_doctor_never_run_settings() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    let install = || cli(&["init", path, "--client", "both", "--auto", "--write"]);
    let check = || cli(&["doctor", path]);
    assert!(!check().status.success());
    assert!(install().status.success());
    let result = check();
    assert!(result.status.success());
    assert_eq!(
        String::from_utf8(result.stdout)
            .unwrap()
            .matches(": auto")
            .count(),
        2
    );
    fs::remove_file(repo.0.join(".codex/hooks.json")).unwrap();
    assert!(install().status.success());
    assert!(check().status.success());
    fs::remove_file(repo.0.join(".codex/hooks.json")).unwrap();
    let settings = repo.0.join(".claude/settings.local.json");
    fs::write(&settings, "{broken").unwrap();
    assert!(!install().status.success());
    assert!(!repo.0.join(".codex/hooks.json").exists());
    assert!(!check().status.success());
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{broken");
    fs::remove_file(&settings).unwrap();
    std::os::unix::fs::symlink("/dev/null", &settings).unwrap();
    assert!(!check().status.success());
    assert!(!install().status.success());
}

#[test]
fn catalog_locks_evidence_to_opt_in_sources_and_reports_gaps() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    for (file, source) in [
        (
            "config/routes.rb",
            r#"Rails.application.routes.draw do
  namespace :admin do
    get "users/:id", to: "users#show"
  end
  resources :books
  get dynamic, to: "bad#show"
  post "/posts", to: "posts#create"
end"#,
        ),
        (
            "app/controllers/admin/users_controller.rb",
            "module Admin; class UsersController < ApplicationController; def show; end; end; end",
        ),
        (
            "app/models/post.rb",
            "class Post < ApplicationRecord; belongs_to :author; has_many :books, through: :shelf; end",
        ),
        ("app/models/broken.rb", "class Broken <"),
        (
            "app/api/users/route.ts",
            "export const POST = async () => 1; export function GET() {}\nexport {DELETE} from './other'; export const PUT = factory(); export * from './third';",
        ),
        (
            "app/(private)/blog/[id]/page.tsx",
            "export default function Blog(){return <div/>}",
        ),
        ("pages/about.tsx", "export default () => <div/>"),
        (
            "app/@slot/page.tsx",
            "export default function Unsupported(){return 1}",
        ),
        (
            "lib/util.ts",
            "import {v} from './types'; type DTO = string; export function save() {}",
        ),
        ("lib/other.rb", "class DoNotIndex; end"),
    ] {
        let dest = repo.0.join(file);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, source).unwrap()
    }
    assert!(repo.run().status.success());
    assert!(
        repo.graph()
            .metadata
            .source_index
            .unwrap()
            .catalog
            .is_none()
    );
    let result = cli(&["analyze", path, "--catalog"]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let graph = repo.graph();
    assert_eq!(
        graph.schema_version,
        codebasecanvas_analyzer::SchemaVersion::V012
    );
    let index = graph.metadata.source_index.as_ref().unwrap();
    let facts = index.catalog.as_ref().unwrap();
    let names: Vec<_> = facts.iter().map(|f| f.name.as_str()).collect();
    for expected in [
        "GET /admin/users/:id",
        "POST /posts",
        "resources /books",
        "Admin::UsersController.show",
        "Post belongs_to",
        "Post has_many",
        "Association options or scope",
        "Missing or ambiguous controller declaration",
        "Ruby parse error",
        "POST /api/users",
        "Indirect or unsupported DELETE export",
        "Indirect or unsupported PUT export",
        "Unexpanded route exports",
        "GET /api/users",
        "/blog/[id]",
        "/about",
        "Unsupported Next.js segment",
        "./types",
        "save",
        "DTO",
        "Unsupported or dynamic Rails route",
    ] {
        assert!(names.contains(&expected), "{expected} in {names:?}");
    }
    assert!(!names.contains(&"DoNotIndex"));
    assert!(
        facts
            .iter()
            .any(|f| f.name == "POST /posts" && f.target.is_none())
    );
    let hit = cli(&[
        "mermaid",
        path,
        "--view",
        "catalog",
        "--focus",
        "Admin::UsersController.show",
    ]);
    assert!(hit.status.success());
    let text = String::from_utf8(hit.stdout).unwrap();
    assert!(
        text.contains("GET /admin/users/:id")
            && text.contains("config/routes.rb:3")
            && text.contains("ControllerMethod")
            && !text.contains("bad"),
        "{text}"
    );
    let mut wire = serde_json::to_value(&graph).unwrap();
    wire["schemaVersion"] = "0.1.1".into();
    assert!(SystemGraph::from_json(&wire.to_string()).is_err());
    wire["schemaVersion"] = "0.1.2".into();
    wire["metadata"]["sourceIndex"]["catalog"][0]["file"] = "other.rb".into();
    assert!(SystemGraph::from_json(&wire.to_string()).is_err());
}

#[test]
fn changed_files_preserve_unknown_paths_and_transitive_distance() {
    use std::{io::Write, process::Stdio};
    let repo = Repo::new();
    repo.copy_fixture();
    let path = repo.0.to_str().unwrap();
    let change = |input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
            .args(["changes", path])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    };
    for invalid in [
        b"../path\0".as_slice(),
        b"file.ts\n",
        b"\0",
        b"/tmp/out.ts\0",
    ] {
        assert!(!change(invalid).status.success());
    }
    let out = change(b"src/users/user.repository.ts\0deleted.ts\0");
    assert!(out.status.success());
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["unknownFiles"], serde_json::json!(["deleted.ts"]));
    for (name, depth) in [
        ("UserRepository", 0),
        ("UsersService", 1),
        ("UsersController", 2),
    ] {
        assert!(
            value["affected"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["symbol"] == name && n["depth"] == depth),
            "{value}"
        );
    }
    let transitive = cli(&[
        "mermaid",
        path,
        "--view",
        "transitive",
        "--focus",
        "UserRepository",
    ]);
    assert!(String::from_utf8_lossy(&transitive.stdout).contains("UsersController"));
    assert!(
        !cli(&["mermaid", path, "--view", "transitive"])
            .status
            .success()
    );
    assert!(!repo.output().exists());
}

#[test]
fn static_module_syntax_is_visible_without_inventing_provider_edges() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("app.ts"),"import {Module,forwardRef} from '@nestjs/common';
        @Module({}) class Child {}
        class Engine {}
        @Module({imports:[forwardRef(()=>Child),Child.register()],providers:[{provide:TOKEN,useClass:Engine},{provide:OTHER,useClass:Engine,...unknown}]}) class ParentModule {}").unwrap();
    let out = cli(&["mermaid", path, "--focus", "ParentModule"]);
    let diagram = String::from_utf8(out.stdout).unwrap();
    assert!(
        diagram.contains("forwardRef callback identifier Child")
            && diagram.contains("provide TOKEN useClass Engine")
            && diagram.contains("call Child.register")
            && !diagram.contains("provide OTHER"),
        "{diagram}"
    );
    assert!(!diagram.contains("registers") && diagram.contains("UNKNOWN"));
}

#[test]
fn local_route_evidence_keeps_excluded_reference_visible() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"baseUrl":"."},"references":[{"path":"../other"}]}"#,
    )
    .unwrap();
    fs::write(repo.0.join("api.ts"),"import {Controller,Get} from '@nestjs/common'; @Controller('items') class ItemsController { @Get() list(){} }").unwrap();
    let out = cli(&["mermaid", repo.0.to_str().unwrap(), "--focus", "GET /items"]);
    let diagram = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success()
            && diagram.contains("ItemsController.list")
            && diagram.contains("TS_IMPORT_BOUNDARYVIOLATION tsconfig.json")
            && !diagram.contains("../other"),
        "{diagram}"
    );
}

fn trace_diagram(repo: &Repo, focus: &str) -> String {
    let result = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "trace",
        "--focus",
        focus,
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}
#[test]
fn trace_from_api_to_mapped_column_and_back() {
    use std::{io::Write, process::Stdio};
    let repo = Repo::new();
    for (name, body) in [
        (
            "schema.prisma",
            r#"model User {
 id Int @id
 email String @map("email_address")
 @@map("users")
}"#,
        ),
        ("tools.ts", "export const clean = (value:string) => value;"),
        (
            "user.service.ts",
            r#"import {Injectable} from '@nestjs/common';
import {clean as trim} from './tools'; import {PrismaClient} from '@prisma/client'; class PrismaService extends PrismaClient {}
@Injectable() export class UserService {
 constructor(private readonly prisma:PrismaService){}
 find(dto:LookupDto) {
  trim(dto.email);
  return this.prisma.user.findUnique({
   where: { email: dto.email },
   select: { id: true, email: false }
  });
 }
}"#,
        ),
        (
            "api.ts",
            r#"import {Controller,Get} from '@nestjs/common';
import {UserService} from './user.service';
@Controller('users') class ApiController {
 constructor(private readonly users:UserService){}
 @Get() list(dto:LookupDto) {return this.users.find(dto)}
}"#,
        ),
        (
            "rename.sql",
            "ALTER TABLE users RENAME COLUMN email_address TO email;",
        ),
    ] {
        fs::write(repo.0.join(name), body).unwrap();
    }
    let diagram = trace_diagram(&repo, "GET /users");
    for token in [
        "ApiController.list",
        "UserService.find",
        "User.email",
        "users.email_address",
        "user.service.ts:8",
        "findUnique L7 where",
        "clean",
        "this.users.find",
    ] {
        assert!(diagram.contains(token), "{token} missing in {diagram}");
    }
    let reverse = trace_diagram(&repo, "users.email_address");
    assert!(reverse.contains("GET /users"), "{reverse}");
    let path = repo.0.to_str().unwrap();
    let mut proc = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
        .args(["changes", path, "--trace"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    proc.stdin
        .take()
        .unwrap()
        .write_all(b"rename.sql\0")
        .unwrap();
    let change = proc.wait_with_output().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&change.stdout).unwrap();
    assert!(
        value["traceCandidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["from"] == "api.ts:5::GET /users"),
        "{value}"
    );
    assert!(
        !value["trace"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["file"] == "api.ts")
    );
    assert!(reverse.contains("Candidate Column DB identity UNKNOWN"));
    let result = cli(&["analyze", path, "--trace"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut wire = serde_json::to_value(repo.graph()).unwrap();
    let facts = &wire["metadata"]["sourceIndex"]["trace"];
    assert!(
        facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "call" && f["to"] == "tools.ts::clean"),
        "{facts}"
    );
    assert!(
        !facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "select" && f["to"] == "schema.prisma::User.email")
    );
    assert!(
        facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "return"
                && f["from"] == "tools.ts::clean#1"
                && f["to"] == "tools.ts::clean#result")
    );
    wire["metadata"]["sourceIndex"]["trace"][0]["file"] = "absent.ts".into();
    assert!(SystemGraph::from_json(&wire.to_string()).is_err());
    for (question, tokens) in [
        (
            "Review src and prisma/schema.prisma. Which other function does ApiController.list call?",
            &[
                "call L5 this.users.find constructor type UserService L4",
                "user.service.ts:5",
            ][..],
        ),
        (
            "対象は .ts と schema.prisma。UserService.find から別ファイルに処理を渡す箇所とDBカラムは？",
            &[
                "clean tools.ts:1",
                "call L6 import trim",
                "findUnique L7 where key L8",
            ][..],
        ),
        (
            "User.emailはどの関数から参照されるカラム？",
            &[
                "this.prisma.user.findUnique L7 where key L8",
                "schema.prisma:3",
                "user.service.ts:5",
            ][..],
        ),
        (
            "Which method in UserService uses the column User.email?",
            &["findUnique L7 where", "UserService.find", "User.email"][..],
        ),
        (
            "Which method in ApiController calls UserService.find?",
            &["call L5 this.users.find", "api.ts:5", "user.service.ts:5"][..],
        ),
        (
            "UserService.find から呼び出す関数は？",
            &["clean tools.ts:1 arg1 value L1", "call L6 import trim"][..],
        ),
        (
            "UserService.find のクエリのカラムを教えて。間接参照や変数経由は除いて。",
            &["findUnique L7 where key L8", "User.email"][..],
        ),
        (
            "Which function does UserService.find call? Exclude transitive calls.",
            &["clean tools.ts:1 arg1 value L1", "call L6 import trim"][..],
        ),
        (
            "Which function does UserService.find call, but exclude all transitive calls?",
            &["clean tools.ts:1 arg1 value L1", "call L6 import trim"][..],
        ),
        (
            "ApiController.list からDBまでの経路を教えて、マイグレーションは除いて。",
            &["UserService.find", "users.email_address"][..],
        ),
        (
            "ApiController.list がサービス経由で読むカラムは？",
            &["UserService.find", "users.email_address"][..],
        ),
        (
            "Trace ApiController.list through to the database columns end to end",
            &["UserService.find", "users.email_address"][..],
        ),
        (
            "Trace ApiController.list through to the database columns end to end without changing files",
            &["UserService.find", "users.email_address"][..],
        ),
        (
            "GET /users からDBのカラムまでの経路は？",
            &[
                "ApiController.list",
                "UserService.find",
                "users.email_address",
            ][..],
        ),
    ] {
        let mut hook = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
            .current_dir(&repo.0)
            .args(["hook", ".", "--auto"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        write!(
            hook.stdin.take().unwrap(),
            "{}",
            serde_json::json!({"hook_event_name":"UserPromptSubmit","cwd":path,"prompt":question})
        )
        .unwrap();
        let result = hook.wait_with_output().unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        for token in tokens {
            assert!(text.contains(token), "{question} missing {token}: {text}");
        }
    }
}
#[test]
fn trace_repository_rails_sql_and_unknowns() {
    let repo = Repo::new();
    fs::create_dir_all(repo.0.join("app/models")).unwrap();
    fs::write(
        repo.0.join("app/models/user.rb"),
        "class User < ApplicationRecord\n def self.lookup\n User.where(email: key)\n end\nend",
    )
    .unwrap();
    fs::write(
        repo.0.join("app.ts"),
        r#"import {Repository,Entity,Column} from 'typeorm';
import {InjectRepository} from '@nestjs/typeorm';
@Entity('users') class User {
 @Column({name:'email_address'}) email:string;
}
class UserService {
 constructor(@InjectRepository(User) private readonly repo:Repository<User>){}
 edit(input:Dto) {
  this.repo.update({id:1}, {email:input.email, ...input});
  this.repo.findOne({where:{[input.key]: 1}});
  this.repo.query("SELECT email_address FROM users WHERE id = ?");
  this.repo.query(dynamic);
  this.repo[key]();
 }
}"#,
    )
    .unwrap();
    let diagram = trace_diagram(&repo, "app.ts::User.email");
    for token in ["UserService.edit", "update L9 data", "users.email_address"] {
        assert!(diagram.contains(token), "{token} missing in {diagram}");
    }
    assert!(!diagram.contains("app/models/user.rb"));
    let rails = trace_diagram(&repo, "rails::User.email");
    assert!(
        rails.contains("app/models/user.rb:3")
            && rails.contains("UNKNOWN")
            && !rails.contains("email_address"),
        "{rails}"
    );
    let calls = trace_diagram(&repo, "UserService.edit");
    for word in [
        "UNKNOWN",
        "spread",
        "computed",
        "dynamic SQL",
        "SQL",
        "User.id",
    ] {
        assert!(calls.contains(word), "{calls}")
    }
    assert!(!calls.contains("User.key"));
}

#[test]
fn trace_rejects_impostors_missing_fields_and_unsafe_links() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    fs::write(repo.0.join("schema.prisma"), "model User {\n id Int\n}\n").unwrap();
    fs::write(
        repo.0.join("test.ts"),
        r#"
import {PrismaClient} from '@prisma/client';
class FakePrisma {}
class Store {
 constructor(private pretend:FakePrisma, private real:PrismaClient){}
 get(dto:Input){
   this.pretend.user.update({data:{id:1}});
   this.real.user.update({where:{missing:dto.a},data:{id:dto.b}});
   this.real.user.update({where:{id:dto.a},data:{id:out}});
   object.query('UPDATE users SET email = $1');
   return local;
 }
 direct(dto:Input){this.real.user.update({where:{id:dto.a},data:{id:dto.b}})}
}
function inner(a:number){return a}
function outer(dto:Input){return inner(dto.a)}
class Wrap { own(a:Input){return this.read(a.b)} read(value:number){return value} }
"#,
    )
    .unwrap();
    fs::write(repo.0.join("migration.sql"),"-- test\nSELECT NULL, CURRENT_DATE FROM users;\nSELECT 'not; a column' FROM users;\nALTER TABLE users DROP COLUMN name;").unwrap();
    let path = repo.0.to_str().unwrap();
    assert!(cli(&["analyze", path, "--trace"]).status.success());
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    assert!(!facts.iter().any(|f| f.to == "users.email"
        || (f.file == "migration.sql" && f.kind == Kind::Select)
        || (f.line == 7 && f.kind == Kind::Update)));
    assert!(
        facts
            .iter()
            .any(|f| f.to == "users.name" && f.line == 4 && f.kind == Kind::Alter)
    );
    assert!(
        facts
            .iter()
            .any(|f| f.to == "schema.prisma::User.missing" && f.kind == Kind::Unknown)
    );
    for note in ["unverified Prisma", "local flow", "returned local"] {
        assert!(
            facts
                .iter()
                .any(|f| f.kind == Kind::Unknown && f.note.contains(note)),
            "{note} {facts:?}"
        );
    }
    assert!(
        !facts
            .iter()
            .any(|f| f.from == "test.ts::Store.get#1.b" && f.link())
    );
    assert!(facts.iter().any(|f| f.from == "test.ts::Store.direct#1.b"
        && f.kind == Kind::Argument
        && f.to == "schema.prisma::User.id"));
    for (from, to, kind) in [
        ("Wrap.own", "Wrap.read", Kind::Call),
        ("Wrap.own#1", "Wrap.own#1.b", Kind::Argument),
        ("Wrap.own#1.b", "Wrap.read#1", Kind::Argument),
        ("Wrap.read#result", "Wrap.own#result", Kind::Return),
    ] {
        assert!(
            facts.iter().any(|f| f.from == format!("test.ts::{from}")
                && f.to == format!("test.ts::{to}")
                && f.kind == kind),
            "{from} -> {to}"
        );
    }
    assert!(facts.iter().any(|f| f.from == "test.ts::inner#result"
        && f.to == "test.ts::outer#result"
        && f.kind == Kind::Return));
}

#[test]
fn trace_confines_binding_resolution_and_reports_same_name_collisions() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"rootDirs":["src","generated"]}}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("a.ts"),
        "export function thing(x:string){return x}",
    )
    .unwrap();
    fs::write(
        repo.0.join("b.ts"),
        "import {thing} from './a'; export function run(x:string){return thing(x)}",
    )
    .unwrap();
    assert!(cli(&["analyze", path, "--trace"]).status.success());
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    assert!(
        !facts
            .iter()
            .any(|f| f.file == "b.ts" && (f.from.contains("a.ts::") || f.to.contains("a.ts::")))
    );
    assert!(facts.iter().any(|f| f.from == "b.ts::run"
        && f.kind == Kind::Unknown
        && f.note.contains("UnsupportedConfig")));
}

#[test]
fn trace_rails_table_requires_explicit_mapping() {
    let repo = Repo::new();
    for path in ["config", "app/controllers", "app/models", "db/migrate"] {
        fs::create_dir_all(repo.0.join(path)).unwrap();
    }
    for (file, text) in [
        (
            "config/routes.rb",
            "Rails.application.routes.draw do\n get '/users', to: 'users#index'\nend",
        ),
        (
            "app/models/user.rb",
            "class User < ApplicationRecord\n self.table_name = 'accounts'\nend",
        ),
        (
            "app/controllers/users_controller.rb",
            "class UsersController < ApplicationController\n def index\n User.where(email: key)\n end\nend",
        ),
        (
            "db/schema.rb",
            "ActiveRecord::Schema.define do\n create_table 'accounts' do |t|\n  t.string 'email'\n end\nend",
        ),
        (
            "db/migrate/rename.rb",
            "class Rename\n def change\n rename_column :accounts, :email, :address\n end\nend",
        ),
    ] {
        fs::write(repo.0.join(file), text).unwrap();
    }
    fs::write(repo.0.join("app/controllers/admin.rb"), "module Admin\n class UsersController\n def index\n User.where(email: key)\n end\n end\nend").unwrap();
    fs::write(repo.0.join("api.ts"), "import {Controller, Get} from '@nestjs/common';\n@Controller('users') class ApiController { @Get() list() {} }").unwrap();
    let collision = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "trace",
        "--focus",
        "GET /users",
    ]);
    assert!(!collision.status.success());
    assert!(String::from_utf8_lossy(&collision.stderr).contains("ambiguous"));
    let text = trace_diagram(&repo, "accounts.email");
    assert!(
        !text.contains("ApiController") && !text.contains("Admin.UsersController"),
        "{text}"
    );
    assert!(trace_diagram(&repo, "Admin.UsersController.index").contains("namespaced scope"));
    for item in [
        "UsersController.index",
        "GET /users",
        "rename_column",
        "db/schema.rb:3",
        "User.email",
    ] {
        assert!(text.contains(item), "{item} missing {text}");
    }
}

#[test]
fn trace_rejects_hidden_sql_and_argument_mutation() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    fs::write(
        repo.0.join("statement.sql"),
        "SELECT [x; UPDATE users SET email = 1; y] FROM t;",
    )
    .unwrap();
    fs::write(
        repo.0.join("schema.prisma"),
        "model User {\n email String\n}\n",
    )
    .unwrap();
    fs::write(
        repo.0.join("app.ts"),
        r#"import {PrismaClient} from '@prisma/client';
function save(x: string){return x}
function edit(dto: Input) {
 dto.email = "override";
 return save(dto.email);
}
function erase(dto: Input){delete dto.email; return dto.email}
function alias(dto: Input){ const copy=dto; copy.email = "x"; return dto.email}
function transform(a: string, b: string){return save(a + b)}
class Store {
 constructor(private client: PrismaClient){}
 find(dto: Input){dto.email = "a";
 this.client.user.update({where: {email: dto.email+"x"}, data: {email: dto.email}});
 }
}
function pass(dto: Input){ mutate(dto.profile); return save(dto.profile.email) }
function wrap(dto: Input){ const a={p:dto.profile}; a.p.email="x"; return dto.profile.email }
function loop(dto: Input){ while (ok) { save(dto.email); dto.email="x"; } }
"#,
    )
    .unwrap();
    assert!(
        cli(&["analyze", repo.0.to_str().unwrap(), "--trace"])
            .status
            .success()
    );
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    for line in [5, 7, 8, 9, 13, 16, 17, 18] {
        assert!(
            facts
                .iter()
                .any(|f| f.file == "app.ts" && f.kind == Kind::Unknown && f.line == line),
            "missing unknown at {line}: {facts:?}"
        );
    }
    assert!(!facts.iter().any(|f| (f.from.ends_with("#1.email")
        || f.from.ends_with("#1.profile.email"))
        && f.link()));
    assert!(
        !facts
            .iter()
            .any(|f| f.file == "statement.sql" && f.kind != Kind::Unknown)
    );
    assert!(facts.iter().any(|f| f.file == "statement.sql"
        && f.kind == Kind::Unknown
        && f.note.contains("dialect")));
    assert!(
        facts
            .iter()
            .any(|f| f.line == 13 && f.note.contains("derived field"))
    );
}

#[test]
fn trace_rejects_ambiguous_rails_constants_across_files() {
    let repo = Repo::new();
    fs::create_dir_all(repo.0.join("app/models")).unwrap();
    fs::create_dir_all(repo.0.join("db")).unwrap();
    fs::write(
        repo.0.join("app/models/user.rb"),
        "class User < ApplicationRecord\n self.table_name = 'users'\nend",
    )
    .unwrap();
    fs::write(
        repo.0.join("db/schema.rb"),
        "create_table 'users' do |t|\n t.string 'email'\nend",
    )
    .unwrap();
    fs::write(
        repo.0.join("app/models/admin.rb"),
        "class Admin\n def lookup\n User.where(email: key)\n end\nend",
    )
    .unwrap();
    for source in [
        "class Admin\n class User\n end\nend",
        "Admin::User = Class.new(ApplicationRecord)",
        "class ::Admin\n class User\n end\nend",
    ] {
        fs::write(repo.0.join("app/models/shadow.rb"), source).unwrap();
        let diagram = trace_diagram(&repo, "Admin.lookup");
        assert!(
            diagram.contains("UNKNOWN")
                && diagram.contains("ambiguous Ruby constant")
                && !diagram.contains("db/schema.rb"),
            "{diagram}"
        );
    }
}

#[test]
fn trace_typeorm_checks_base_url_shadowing_before_citing_a_column() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"baseUrl":"."}}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("entity.ts"),
        r#"import {Entity, Column} from 'typeorm';
@Entity() export class User {
 @Column()
 email:string;
}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("service.ts"),
        r#"import {Repository} from 'typeorm';
import {InjectRepository} from '@nestjs/typeorm';
import {User} from './entity';
class UserService {
 constructor(@InjectRepository(User) private db:Repository<User>){}
 find(input:Input) {
  return this.db.findOne({
    where:{email:input.email},
    select:["email"]
  });
  this.db.findOne({select:"email"});
  this.db.findOne({select:[["email"]]});
 }
}"#,
    )
    .unwrap();
    let direct = || {
        let result = cli(&[
            "mermaid",
            path,
            "--view",
            "columns",
            "--focus",
            "UserService.find",
        ]);
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap()
    };
    let evidence = direct();
    for expected in [
        "User.email entity.ts:4",
        "UserService.find service.ts:6",
        "findOne L7 where key L8",
        "findOne L7 select string projection item L9",
        "UNKNOWN L11 unsupported TypeORM string projection shape or name",
        "UNKNOWN L12 unsupported TypeORM string projection shape or name",
    ] {
        assert!(evidence.contains(expected), "{evidence}");
    }
    assert_eq!(evidence.matches("projection item").count(), 1);
    fs::write(
        repo.0.join("typeorm.d.ts"),
        "export declare function Column(): any;",
    )
    .unwrap();
    let shadowed = direct();
    assert!(
        shadowed.contains("UNKNOWN") && !shadowed.contains("-->"),
        "{shadowed}"
    );
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"paths":{"type*":["./local/*"]}}}"#,
    )
    .unwrap();
    let intercepted = direct();
    assert!(
        intercepted.contains("UNKNOWN") && !intercepted.contains("-->"),
        "{intercepted}"
    );
}

#[test]
fn trace_rejects_nested_orm_aliases_even_without_root_options() {
    for parent in [
        None,
        Some("{}"),
        Some(r#"{"compilerOptions":{"baseUrl":"."}}"#),
    ] {
        let repo = Repo::new();
        if let Some(config) = parent {
            fs::write(repo.0.join("tsconfig.json"), config).unwrap();
        }
        let dir = repo.0.join("packages/api");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("tsconfig.json"),
            r#"{"compilerOptions":{"paths":{"typeorm":["./fake"]}}}"#,
        )
        .unwrap();
        fs::write(dir.join("fake.ts"), "export function Column(){}").unwrap();
        fs::write(
            dir.join("entity.ts"),
            r#"import { Column,Repository,Entity } from 'typeorm';
@Entity('users') class User { @Column() email:string; }
class Store { constructor(private db:Repository<User>){}
 find(){return this.db.findOneBy({email:"test"})} }"#,
        )
        .unwrap();
        let diagram = trace_diagram(&repo, "Store.find");
        assert!(
            diagram.contains("UNKNOWN") && !diagram.contains("User.email"),
            "{parent:?}: {diagram}"
        );
    }
}

#[test]
fn trace_direct_keeps_source_order_for_multiple_keys_on_the_same_line() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("schema.prisma"),
        "model User {\n zone String\n account String\n}\n",
    )
    .unwrap();
    fs::write(
        repo.0.join("user.ts"),
        r#"import {PrismaClient} from '@prisma/client';
class Users {
 constructor(private client:PrismaClient){}
 read(){return this.client.user.findMany({where:{zone:"x", account:"y"}})}
}
function f(){}
function g(){}
function run(){ f(); g(); f(); }
"#,
    )
    .unwrap();
    let result = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "direct",
        "--focus",
        "Users.read",
    ]);
    let diagram = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success());
    assert!(
        diagram.find("User.zone").unwrap() < diagram.find("User.account").unwrap(),
        "{diagram}"
    );
    assert_eq!(diagram.matches("findMany L4 where key L4").count(), 2);
    let calls = trace_diagram(&repo, "run");
    assert_eq!(calls.matches("Call run to f").count(), 1, "{calls}");
}

#[test]
fn trace_distinguishes_enum_builtin_and_unresolved_field_types() {
    let repo = Repo::new();
    fs::write(repo.0.join("schema.prisma"), "model Task {\n state State\n due DateTime?\n assignee Missing\n}\nenum State {\n OPEN\n DONE\n}\n").unwrap();
    fs::write(
        repo.0.join("task.ts"),
        r#"import {PrismaClient} from '@prisma/client';
class Tasks { constructor(private db:PrismaClient){}
 list(){return this.db.task.findMany({where:{state:State.OPEN,due:{lt:now},assignee:target}})}
}"#,
    )
    .unwrap();
    let out = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "direct",
        "--focus",
        "Tasks.list",
    ]);
    let s = String::from_utf8(out.stdout).unwrap();
    for item in [
        "method list",
        "Task.state schema.prisma:2 Prisma enum State",
        "Task.due schema.prisma:3 Prisma scalar DateTime",
        "UNKNOWN",
        "Task.assignee",
    ] {
        assert!(s.contains(item), "{item} missing: {s}");
    }
    assert_eq!(s.matches("findMany L3 where key L3").count(), 2);
    for invalid in [
        "enum State { OPEN }\nenum State\n{ CLOSED }",
        "enum State { ??? }",
        "enum State {}",
    ] {
        fs::write(
            repo.0.join("schema.prisma"),
            format!("model Task {{\n state State\n}}\n{invalid}\n"),
        )
        .unwrap();
        let diagram = trace_diagram(&repo, "Task.state");
        assert!(
            diagram.contains("UNKNOWN") && !diagram.contains("Prisma enum"),
            "{diagram}"
        );
    }
}

#[test]
fn trace_inherited_config_cites_written_sites_without_linking_them() {
    use codebasecanvas_analyzer::trace::{Kind, reach};
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("tsconfig.json"), r#"{"extends":"@org/base"}"#).unwrap();
    fs::write(
        repo.0.join("models.entity.ts"),
        r#"import {Column} from 'typeorm';
import {PrismaClient} from '@prisma/client';
export class User {
 @Column() email: string
}
export class Data extends PrismaClient {}
export class Reader {
 execute() {}
}
export function read(){}
class Hidden { fetch(){} }
"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("schema.prisma"),
        "model Account {\n name String\n}\n",
    )
    .unwrap();
    fs::write(repo.0.join("api.ts"), r#"import { Repository } from 'typeorm';
import { User, Reader as Renamed, Data, read, Hidden } from './models.entity';
class Api {
 constructor(private repo: Repository<User>, private store: Data, private r: Renamed, private hidden: Hidden){}
 run(){
   this.r.execute();
   this.repo.findOne({where:{email:"x"},select:["email"]});
   this.store.account.findMany({orderBy:{name:'asc'}});
   this.hidden.fetch();
   read();
 }
}"#).unwrap();
    assert!(cli(&["analyze", path, "--trace"]).status.success());
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    let owner = "api.ts::Api.run";
    for key in [
        "models.entity.ts::Reader.execute",
        "models.entity.ts::User.email",
        "schema.prisma::Account.name",
        "models.entity.ts::read",
    ] {
        assert!(
            facts.iter().any(|f| f.from == owner
                && f.to == key
                && f.kind == Kind::Unknown
                && f.note.contains("UnsupportedConfig")
                && !f.link()),
            "{key} {facts:?}"
        );
        assert!(!reach(&facts, &[key].into(), true, true).0.contains(owner));
        let result = cli(&["mermaid", path, "--view", "direct", "--focus", key]);
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success()
                && text.contains("Api.run api.ts:5")
                && text.contains("WRITTEN n1 L")
                && (!key.ends_with("User.email")
                    || text.contains("item this.repo.findOne L7 select string projection"))
                && text.contains("UNKNOWN import binding UnsupportedConfig")
                && !text.contains("-->")
                && !text.contains("-.->"),
            "{text}"
        );
    }
    assert!(
        !facts
            .iter()
            .any(|f| f.from == owner && f.to.ends_with("Hidden.fetch"))
    );
    let reached = reach(&facts, &[owner].into(), false, true).0;
    assert!(
        !reached
            .iter()
            .any(|s| s.starts_with("models.entity.ts::") || s.starts_with("schema.prisma::"))
    );
}

#[test]
fn trace_ordinary_execute_is_a_method_and_suffix_exclusions_are_scoped() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"baseUrl":"."},"exclude":["**/*spec.ts"]}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("store.ts"),
        "export class Store { execute(){} }",
    )
    .unwrap();
    let source = r#"import {Column} from 'typeorm';
import {Store} from './store';
class User { @Column() email:string; }
class Service { constructor(private store:Store){} run(){ this.store.execute() } }"#;
    for file in ["main.ts", "fooSpec.ts"] {
        fs::write(repo.0.join(file), source).unwrap();
    }
    assert!(
        cli(&["analyze", repo.0.to_str().unwrap(), "--trace"])
            .status
            .success()
    );
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    use codebasecanvas_analyzer::trace::Kind;
    assert!(
        facts
            .iter()
            .any(|f| f.kind == Kind::TypedCall && f.to == "store.ts::Store.execute")
    );
    assert!(
        facts
            .iter()
            .any(|f| f.kind == Kind::Column && f.from == "main.ts::User.email")
    );
    assert!(
        !facts
            .iter()
            .any(|f| f.kind == Kind::Column && f.file == "fooSpec.ts")
    );
}

#[test]
fn trace_direct_keeps_interface_and_schema_matches_separate() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("tsconfig.json"), r#"{"extends":"@org/shared"}"#).unwrap();
    fs::write(
        repo.0.join("schema.prisma"),
        "model User {\n roles Role[]\n}\nenum Role {\n ADMIN\n}\n",
    )
    .unwrap();
    fs::write(
        repo.0.join("api.ts"),
        r#"import { PrismaClient } from '@prisma/client';
interface User { roles: string[] }
class Api {
 constructor(private client: PrismaClient){}
 list(){ return this.client.user.findMany({where:{roles:[]}}); }
}"#,
    )
    .unwrap();
    let result = cli(&["mermaid", path, "--view", "direct", "--focus", "User.roles"]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success() && !text.contains("-->"), "{text}");
    for detail in [
        "UNKNOWN ambiguous selector",
        "api.ts:2 interface field",
        "schema.prisma:2 Prisma enum Role list",
        "key this.client.user.findMany L5 where",
        "UNKNOWN import binding",
    ] {
        assert!(text.contains(detail), "{text}");
    }
    let path_lookup = cli(&["mermaid", path, "--view", "trace", "--focus", "User.roles"]);
    assert!(!path_lookup.status.success());
}

#[test]
fn trace_type_only_annotation_does_not_downgrade_a_resolved_repository_token() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("user.ts"),
        "import {Column} from 'typeorm'; export class User { @Column() email:string; }",
    )
    .unwrap();
    fs::write(
        repo.0.join("api.ts"),
        r#"import { Repository } from 'typeorm';
import { InjectRepository } from '@nestjs/typeorm';
import type { User as Row } from './user';
import { User } from './user';
class Api {
 constructor(@InjectRepository(User) private repo: Repository<Row>){}
 run(){ this.repo.findOneBy({email:'x'}); }
}"#,
    )
    .unwrap();
    let result = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "direct",
        "--focus",
        "Api.run",
    ]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(
        result.status.success()
            && text.contains("-->|this.repo.findOneBy L7 where")
            && !text.contains("UnsupportedConfig"),
        "{text}"
    );
}

#[test]
fn trace_inherited_syntax_stays_within_the_visible_source_scope() {
    let repo = Repo::new();
    fs::create_dir(repo.0.join("pkg")).unwrap();
    fs::write(
        repo.0.join("pkg/store.ts"),
        "export class Store { load(){} }",
    )
    .unwrap();
    fs::write(repo.0.join("api.ts"),"import {Store} from './pkg/store'; class Api {constructor(private s:Store){} run(){ this.s.load(); this.s.child.queryById(); }}").unwrap();
    for config in [
        r#"{"extends":"@org/shared","exclude":["pkg"]}"#,
        r#"{"extends":"@org/shared","files":[],"references":[{"path":"./pkg/tsconfig.app.json"}]}"#,
        r#"{"extends":"@org/shared","references":[{"path":"../external"}]}"#,
    ] {
        fs::write(repo.0.join("tsconfig.json"), config).unwrap();
        let result = cli(&[
            "mermaid",
            repo.0.to_str().unwrap(),
            "--view",
            "direct",
            "--focus",
            "Api.run",
        ]);
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success()
                && text.contains("UNKNOWN")
                && text.contains(
                    "nested receiver through Store L1 import unresolved UnsupportedConfig"
                )
                && !text.contains("pkg/store.ts")
                && !text.contains("-->"),
            "{config} {text}"
        );
    }
}

#[test]
fn trace_missing_solution_files_allow_only_unbound_spelling_and_local_gaps() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("tsconfig.json"),r#"{"extends":"../shared.json","files":[],"include":[],"references":[{"path":"./tsconfig.app.json"}]}"#).unwrap();
    fs::write(
        repo.0.join("lib.ts"),
        "export function run(){} export const notCallable=1;",
    )
    .unwrap();
    let name = "x".repeat(980);
    fs::write(repo.0.join("main.ts"),format!("import {{run, notCallable as {name}}} from './lib'; export function main(){{ run(); {name}(); }}")).unwrap();
    let direct = || {
        let result = cli(&["mermaid", path, "--view", "direct", "--focus", "main"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let snapshot = direct();
    assert!(
        snapshot.contains("run lib.ts:1")
            && snapshot.contains("UNKNOWN import binding UnsupportedConfig and project ownership")
            && snapshot.contains("missing or ambiguous declaration")
            && !snapshot.contains("-->"),
        "{snapshot}"
    );
    fs::write(repo.0.join("tsconfig.app.json"), "{}").unwrap();
    let delegated = direct();
    assert!(
        delegated.contains("UNKNOWN")
            && !delegated.contains("lib.ts:1")
            && !delegated.contains("WRITTEN"),
        "{delegated}"
    );
}

#[test]
fn trace_reports_lexical_arrow_sites_without_promoting_callbacks() {
    use codebasecanvas_analyzer::trace::{Kind, reach};
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"include":["src/**/*.ts","src/**/*.d.ts"]}"#,
    )
    .unwrap();
    fs::create_dir(repo.0.join("src")).unwrap();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("src/api.ts"),
        r#"import { Column, Repository } from 'typeorm';
class User { @Column() email: string }
class Store { check() {} }
class Api {
 constructor(private users: Repository<User>, private store: Store) {}
 run(){
   register(() => {
     this.users.update({email:'old'}, {email:'new'});
     this.store.check();
     this.users.query("SELECT price FROM items");
   });
   register(function(){ this.store.check(); register(() => this.store.check()); });
 }
}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("other.ts"),
        "import {Column} from 'typeorm'; class Other { @Column() name:string }",
    )
    .unwrap();
    fs::write(
        repo.0.join("src/button.tsx"),
        "import {Column} from 'typeorm'; class Button { @Column() label:string }",
    )
    .unwrap();
    assert!(cli(&["analyze", path, "--trace"]).status.success());
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    assert!(
        !facts
            .iter()
            .any(|f| f.kind == Kind::Column && f.file != "src/api.ts" || f.to == "items.price")
    );
    let owner = "src/api.ts::Api.run";
    assert_eq!(reach(&facts, &[owner].into(), false, true).0.len(), 1);
    for (key, sites) in [
        ("src/api.ts::User.email", 2),
        ("src/api.ts::Store.check", 1),
    ] {
        let subset: Vec<_> = facts
            .iter()
            .filter(|f| f.from == owner && f.to == key)
            .collect();
        assert_eq!(subset.len(), sites, "{facts:?}");
        assert!(subset.iter().all(|f| f.kind == Kind::Unknown && !f.link()));
        let result = cli(&["mermaid", path, "--view", "direct", "--focus", key]);
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success()
                && text.contains("Api.run src/api.ts:6")
                && text.contains("UNKNOWN nested arrow callback execution")
                && !text.contains("-->")
                && !text.contains("UnsupportedConfig"),
            "{text}"
        );
    }
}

#[test]
fn trace_call_evidence_exposes_import_and_parameter_syntax() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("dep.ts"),
        "export class Store { get(){} } export function load(x:number){}",
    )
    .unwrap();
    fs::write(
        repo.0.join("entry.ts"),
        r#"import {
 Store as S,
 load as read
} from './dep';
class A {
 constructor(private s:S,@Optional() private other:S){}
 view(){ this.s
    .get(); this.other.get(); read(1); read(...xs); }
}"#,
    )
    .unwrap();
    let result = cli(&["mermaid", path, "--view", "direct", "--focus", "A.view"]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success());
    for evidence in [
        "this.s.get constructor type S L6 undecorated parameter relative named import L2",
        "this.other.get constructor type S L6 decorated parameter relative named import L2",
        "import read relative named import L3 written argument count 1",
        "including spread - arity unknown",
        "written argument count 0 callee L8",
    ] {
        assert!(text.contains(evidence), "{text}");
    }
}

#[test]
fn trace_excluded_root_filename_globs_do_not_disable_unrelated_orm_imports() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"exclude":["scratch-*.ts","api.ts*.ts"]}"#,
    )
    .unwrap();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::create_dir(repo.0.join("scratch-nested.ts")).unwrap();
    for file in [
        "api.ts",
        "api.ts.ts",
        "src/user.ts",
        "Scratch-Case.ts",
        "scratch-nested.ts/user.ts",
    ] {
        fs::write(
            repo.0.join(file),
            "import {Column} from 'typeorm'; class User { @Column() email:string; }",
        )
        .unwrap();
    }
    assert!(
        cli(&["analyze", repo.0.to_str().unwrap(), "--trace"])
            .status
            .success()
    );
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    let files: Vec<_> = facts
        .iter()
        .filter(|f| f.kind == Kind::Column)
        .map(|f| f.file.as_str())
        .collect();
    assert_eq!(files, ["api.ts", "src/user.ts"]);
}

#[test]
fn trace_direct_bounds_escaped_output_at_complete_evidence_lines() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("extra.ts"),
        "import {Unsupported} from '../outside';",
    )
    .unwrap();
    let name = "$".repeat(160);
    let calls = format!("this.{name}.get();\n").repeat(22);
    fs::write(repo.0.join("dep.ts"), "export class Dep {get(){}}").unwrap();
    fs::write(repo.0.join("app.ts"),format!("import {{ Dep }} from './dep'; class Api {{ constructor(private {name}: Dep){{}} list(){{\n{calls}}} }}")).unwrap();
    let result = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "direct",
        "--focus",
        "Api.list",
    ]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success() && text.len() <= 16000);
    assert!(
        text.contains("-->|call L2")
            && text.contains("UNKNOWN partial output")
            && text.contains("UNKNOWN repository coverage")
            && text.contains("extra.ts:1"),
        "{text}"
    );
    assert!(
        text.lines()
            .filter(|line| line.contains("-->"))
            .all(|line| line.ends_with("| n1"))
    );
}

#[test]
fn trace_direct_distinguishes_constructor_field_and_type_from_repository_coverage() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"extends":"../base.json"}"#,
    )
    .unwrap();
    fs::write(repo.0.join("dep.ts"), "export class Reader { load(){} }").unwrap();
    fs::write(
        repo.0.join("entry.ts"),
        r#"import {Reader} from './dep';
class A {
 constructor(private reader:
   Reader) {}
 call(){this.reader.load()}
}"#,
    )
    .unwrap();
    let direct = |symbol: &str| {
        let result = cli(&["mermaid", path, "--view", "direct", "--focus", symbol]);
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap()
    };
    let text = direct("A.call");
    for detail in [
        "constructor type Reader L4",
        "field reader L3",
        "UNKNOWN import binding UnsupportedConfig",
        "UNKNOWN repository coverage",
        "tsconfig.json",
    ] {
        assert!(text.contains(detail), "{text}");
    }
    assert!(!text.contains("-->") && !text.contains("UNKNOWN partial output"));
    let missing = direct("Missing.name");
    assert!(
        missing.contains("UNKNOWN no matching static trace for Missing.name")
            && missing.contains("UNKNOWN repository coverage")
            && missing.contains("tsconfig.json"),
        "{missing}"
    );
}

#[test]
fn trace_preserves_argument_count_and_hyphenated_physical_candidates() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    let name = "receiver".repeat(10);
    fs::write(
        repo.0.join("schema.prisma"),
        r#"model Cart {
 id Int @map("item-id")
 bad Int @map("ambiguous.name")
 @@map("cart-items")
}"#,
    )
    .unwrap();
    fs::write(repo.0.join("app.ts"),format!("class Store {{ load(id:number){{}} }} class Service {{constructor(private {name}:Store){{}} run(){{this.{name}.load(3)}} }}")).unwrap();
    let result = cli(&[
        "mermaid",
        path,
        "--view",
        "direct",
        "--focus",
        "Service.run",
    ]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(
        result.status.success() && text.contains("written argument count 1"),
        "{text}"
    );
    let diagram = trace_diagram(&repo, "Cart.id");
    assert!(
        diagram.contains("cart-items.item-id")
            && diagram.contains("Candidate Column DB identity UNKNOWN"),
        "{diagram}"
    );
    let bad = trace_diagram(&repo, "Cart.bad");
    assert!(
        bad.contains("unsupported Prisma mapping") && !bad.contains("ambiguous.name"),
        "{bad}"
    );
}

#[test]
fn trace_declaration_only_glob_does_not_grant_ownership_of_ts_files() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"include":["src/**/*.d.ts"]}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("src/entry.ts"),
        "import {Column} from 'typeorm'; class User { @Column() email:string }",
    )
    .unwrap();
    assert!(
        cli(&["analyze", repo.0.to_str().unwrap(), "--trace"])
            .status
            .success()
    );
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    assert!(!facts.iter().any(|f| f.kind == Kind::Column));
}

#[test]
fn trace_keeps_column_and_method_identity_when_receiver_details_exceed_wire_limit() {
    use codebasecanvas_analyzer::trace::Kind;
    let repo = Repo::new();
    let db = "a".repeat(1000);
    let store = "b".repeat(700);
    fs::write(repo.0.join("schema.prisma"), "model User {\n id Int\n}\n").unwrap();
    fs::write(
        repo.0.join("api.ts"),
        format!(
            r#"import {{PrismaClient}} from '@prisma/client';
class Store {{ load(){{}} }}
class Api {{
 constructor(private {db}:PrismaClient,private {store}:Store){{}}
 run(){{
 this.{db}.user.findUnique({{where:{{id:1}}}});
 this.{store}.load();
 }}
}}"#
        ),
    )
    .unwrap();
    assert!(
        cli(&["analyze", repo.0.to_str().unwrap(), "--trace"])
            .status
            .success()
    );
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    for (kind, to, line) in [
        (Kind::Filter, "schema.prisma::User.id", 6),
        (Kind::TypedCall, "api.ts::Store.load", 7),
    ] {
        assert!(facts.iter().any(|f| f.kind == kind
            && f.from == "api.ts::Api.run"
            && f.to == to
            && f.line == line
            && f.note.contains("receiver omitted at display limit")));
    }
}

#[test]
fn trace_out_of_scope_paths_keep_only_written_orm_evidence() {
    use codebasecanvas_analyzer::trace::{Kind, reach};
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("schema.prisma"), "model Row {\n id Int\n}\n").unwrap();
    fs::write(
        repo.0.join("db.ts"),
        "import {PrismaClient} from '@prisma/client'; export class Store extends PrismaClient {}",
    )
    .unwrap();
    fs::write(
        repo.0.join("api.ts"),
        r#"import {Store} from './db';
class Api {
 constructor(private db:Store){}
 load(){ return this.db.row.findUnique({where:{id:1}}) }
}"#,
    )
    .unwrap();
    for paths in [
        r#"{"lib/*":["../lib/*"]}"#,
        r#"{"@prisma/client":["./node_modules/.prisma/client"]}"#,
    ] {
        fs::write(
            repo.0.join("tsconfig.json"),
            format!(r#"{{"compilerOptions":{{"baseUrl":".","paths":{paths}}}}}"#),
        )
        .unwrap();
        let result = cli(&["mermaid", path, "--view", "direct", "--focus", "Row.id"]);
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success()
                && text.contains("TS_IMPORT_BOUNDARYVIOLATION")
                && text.contains("Api.load api.ts:4")
                && text.contains("WRITTEN n1 L4 key this.db.row.findUnique L4 where")
                && text.contains("UNKNOWN import binding")
                && !text.contains("-->")
                && !text.contains("-.->"),
            "{text}"
        );
    }
    assert!(cli(&["analyze", path, "--trace"]).status.success());
    let facts = repo.graph().metadata.source_index.unwrap().trace.unwrap();
    assert!(!facts.iter().any(|f| f.kind == Kind::Filter));
    assert!(
        !reach(&facts, &["schema.prisma::Row.id"].into(), true, true)
            .0
            .contains("api.ts::Api.load")
    );
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"exclude":["db.ts"],"compilerOptions":{"paths":{"other":["../lib"]}}}"#,
    )
    .unwrap();
    let result = cli(&["mermaid", path, "--view", "direct", "--focus", "Row.id"]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(
        result.status.success()
            && text.contains("unverified Prisma client origin")
            && !text.contains("WRITTEN"),
        "{text}"
    );
}

#[test]
fn trace_relative_import_keeps_significant_spaces_in_directory_names() {
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"extends":"../missing.json"}"#,
    )
    .unwrap();
    for dir in ["db", "db "] {
        fs::create_dir(repo.0.join(dir)).unwrap();
        fs::write(
            repo.0.join(dir).join("row.entity.ts"),
            "import {Column} from 'typeorm'; export class Row { @Column() id:number }",
        )
        .unwrap();
    }
    fs::write(repo.0.join("api.ts"),r#"import {Repository} from 'typeorm';
import {Row} from './db /row.entity';
class Api { constructor(private repo:Repository<Row>){} get(){return this.repo.findOneBy({id:1})} }"#).unwrap();
    let result = cli(&[
        "mermaid",
        repo.0.to_str().unwrap(),
        "--view",
        "direct",
        "--focus",
        "Api.get",
    ]);
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(
        result.status.success()
            && text.contains("Row.id db /row.entity.ts:1")
            && !text.contains("db/row.entity.ts")
            && text.contains("WRITTEN")
            && text.contains("UNKNOWN import binding")
            && !text.contains("-->"),
        "{text}"
    );
}

#[test]
fn cycles_are_separate_and_have_source_witnesses() {
    use std::{io::Write, process::Stdio};
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(repo.0.join("a.ts"),"import {Module, forwardRef as later, Injectable, Inject} from '@nestjs/common';\nimport {BModule,BService} from\n './b';\n@Module({imports:[later(()=>\n BModule)]}) export class AModule {}\n@Injectable() export class AService {constructor(@Inject(later(()=>BService)) b:BService){}}\nexport function recurse(){return recurse()}\n").unwrap();
    fs::write(repo.0.join("b.ts"),"import {Module, Injectable} from '@nestjs/common';\nimport {AModule,AService} from './a';\n@Module({imports:[AModule]}) export class BModule {}\n@Injectable() export class BService { constructor(a:AService){} }\n").unwrap();
    fs::write(repo.0.join("c.ts"),"import './b';\nimport type {BModule} from './b';\nimport './missing';\nimport {Module} from '@nestjs/common';\nimport {AModule} from './a';\nconst forwardRef=(f:any)=>f();\n@Module({imports:[forwardRef(()=>AModule)]}) export class FakeModule {}").unwrap();
    let result = cli(&["analyze", path, "--cycles"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let g = repo.graph();
    let layers = g
        .metadata
        .source_index
        .as_ref()
        .unwrap()
        .cycles
        .as_ref()
        .unwrap();
    assert_eq!(layers[0].groups, vec![vec![0, 1]]);
    assert!(
        layers[0]
            .links
            .iter()
            .any(|e| e.detail == "type import ./b")
    );
    assert_eq!(layers[1].links.len(), 2, "{:?}", layers[1]);
    assert_eq!(layers[2].groups.len(), 1, "{:?}", layers[2]);
    assert_eq!(layers[3].groups.len(), 1, "{:?}", layers[3]);
    let render = |view: &str, name: &str| {
        let r = cli(&["mermaid", path, "--view", view, "--focus", name]);
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    };
    let modules = render("cycles", "AModule");
    assert!(
        modules.contains("forwardRef L5") && modules.contains("direct L3"),
        "{modules}"
    );
    let files = render("cycle-impact", "a.ts -> c.ts");
    assert!(
        files.contains("import ./a L5") && files.contains("c.ts:3") && files.contains("UNKNOWN"),
        "{files}"
    );
    assert!(render("cycles", "a.ts").contains("import ./b L3"));
    assert!(render("cycles", "FakeModule").contains("UNKNOWN no return"));
    // Only import gaps belong in a module cycle. A provider with the same
    // diagnostic code and source line must still be visible in the graph.
    fs::write(repo.0.join("fields.ts"), "import {Module} from '@nestjs/common';\n@Module({providers:[build()]}) export class ProviderModule {}\n@Module({imports:[build()],providers:[build()]}) export class MixedModule {}").unwrap();
    let result = cli(&["analyze", path, "--cycles"]);
    assert!(result.status.success());
    let indexed = repo.graph();
    assert!(
        indexed
            .diagnostics
            .iter()
            .any(|d| d.file.as_deref() == Some("fields.ts")
                && d.line == Some(2)
                && d.code == "unsupported_module_dynamic")
    );
    let gaps = &indexed
        .metadata
        .source_index
        .as_ref()
        .unwrap()
        .cycles
        .as_ref()
        .unwrap()[1]
        .gaps;
    assert!(!gaps.iter().any(|g| g.file == "fields.ts" && g.line == 2));
    assert!(
        gaps.iter().any(|g| g.file == "fields.ts"
            && g.line == 3
            && g.reason == "unsupported_module_dynamic")
    );
    fs::write(repo.0.join("bad.ts"), "const x = (").unwrap();
    fs::write(
        repo.0.join("mod.ts"),
        "export function recurseModule(){return recurseModule()}",
    )
    .unwrap();
    assert!(render("cycles", "recurseModule").contains("1 SCC members"));
    assert!(render("condensed", "a.ts").contains("SCC 2"));
    assert!(render("cuts", "a.ts").contains("undirected"));
    let run = |args: &[&str], input: &[u8]| {
        let mut proc = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
            .current_dir(&repo.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        proc.stdin.take().unwrap().write_all(input).unwrap();
        let result = proc.wait_with_output().unwrap();
        assert!(result.status.success());
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    for (question, evidence) in [
        ("AModuleからの循環依存を教えて", "forwardRef L5"),
        (
            "Use .ts, ignore *.spec.ts, .test.ts and .d.ts. Which @Module imports form a cycle from AModule?",
            "forwardRef L5",
        ),
        (
            "Affect b.ts by changing a.ts. Ignore .tsx and .spec.ts.",
            "import ./a L2",
        ),
        (
            "@Module の imports で AModule の循環依存を教えて",
            "forwardRef L5",
        ),
        (
            "AModuleからBModuleへの変更影響と`forwardRef`の有無",
            "direct L3",
        ),
        ("How does changing `a.ts` affect `c.ts`?", "import ./a L5"),
        (
            "`c.ts` への影響を `a.ts` を変更した場合で調べて",
            "import ./a L5",
        ),
    ] {
        let event =
            serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":question,"cwd":path});
        let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
        let context = hook["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            context.contains("CodebaseCanvas MCP")
                && context.contains(evidence)
                && !context.contains("%% Step "),
            "{context}"
        );
    }
    fs::write(
        repo.0.join("hub.ts"),
        "import './left'; import './right';\nimport './missing-hub';",
    )
    .unwrap();
    fs::write(
        repo.0.join("left.ts"),
        "import './hub';\nimport './missing-left';",
    )
    .unwrap();
    fs::write(repo.0.join("right.ts"), "import './hub';").unwrap();
    for (prompt, expected) in [
        (
            "hub.ts の強連結成分の全メンバーは？",
            ["left.ts", "right.ts", "Other SCC members"],
        ),
        (
            "hub.ts を変更した場合の left.ts への影響は？",
            ["hub.ts:2", "left.ts:2", "import ./hub L1"],
        ),
    ] {
        let event =
            serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":prompt,"cwd":path});
        let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
        let context = hook["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(expected.iter().all(|s| context.contains(s)), "{context}");
        assert!(
            context.find("-->").unwrap() < context.find("%% UNKNOWN").unwrap(),
            "{context}"
        );
    }
    for (prompt, path_only) in [
        ("hub.ts からの最短の循環依存を調べて", true),
        ("Show the shortest cycle from hub.ts", true),
        (
            "Show each node mutually reachable with hub.ts, not just the shortest cycle.",
            false,
        ),
        (
            "hub.ts の最短閉路だけでなく各ノードの相互到達を教えて",
            false,
        ),
        ("hub.ts の最短の閉路と強連結成分の全メンバーは？", false),
        (
            "Show the shortest cycle and other SCC members of hub.ts",
            false,
        ),
    ] {
        let event =
            serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":prompt,"cwd":path});
        let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
        let context = hook["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            context.contains("3 SCC members")
                && context.contains("hub.ts:2")
                && context.contains("Shortest cycle - 2 edges"),
            "{context}"
        );
        assert_eq!(
            context.contains("Other members omitted (path only) - 1"),
            path_only,
            "{context}"
        );
        assert_ne!(
            context.contains("Other SCC members"),
            path_only,
            "{context}"
        );
    }
    fs::write(repo.0.join("shop.ts"),"import {Module} from '@nestjs/common';\n@Module({}) export class ShopArea {}\n@Module({imports:[ShopArea]}) export class RootModule {}").unwrap();
    for prompt in [
        "ShopArea の変更が RootModule にどう影響する？ NestJSの @Module の imports で調べて。",
        "RootModule への影響を `ShopArea` の変更で調べて。@Module importsで。未確認なら `UNKNOWN` と返して。",
        "How would changing ShopArea affect RootModule? Use NestJS @Module imports.",
        "Show the impact from `ShopArea` to RootModule in @Module imports.",
    ] {
        let event =
            serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":prompt,"cwd":path});
        let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
        let context = hook["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            context.contains("ShopArea")
                && context.contains("RootModule")
                && context.contains("direct L3")
                && context.contains("re-export"),
            "{context}"
        );
    }
    fs::write(
        repo.0.join("token.ts"),
        "export class TokenModule {} export class BareName {}",
    )
    .unwrap();
    let query = serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":"@Module imports の `token.ts::BareName` の循環は？","cwd":path});
    let missing = run(&["hook", ".", "--auto"], query.to_string().as_bytes());
    assert!(
        missing["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("unknown"),
        "{missing}"
    );
    let event = serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":"@Module の imports で TokenModule の循環依存は？","cwd":path});
    let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
    let context = hook["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.contains("unknown") && !context.contains("Requested injection tokens"),
        "{context}"
    );
    fs::write(repo.0.join("token.ts"), "import {Module} from '@nestjs/common';\n@Module({}) export class TokenModule { constructor(other:OtherModule){} }\n@Module({}) export class OtherModule { constructor(token:TokenModule){} }").unwrap();
    for (prompt, expected) in [
        (
            "TokenModule の DI トークンの循環を教えて。@Module の imports は除いて。",
            "2 SCC members",
        ),
        (
            "Which injection token cycle contains TokenModule? Ignore @Module imports.",
            "2 SCC members",
        ),
        (
            "Which cycle contains TokenModule? Ignore @Module imports.",
            "Unclear dependency layer",
        ),
        (
            "Which @Module imports form a cycle from TokenModule? Ignore DI tokens.",
            "UNKNOWN no return",
        ),
    ] {
        let event =
            serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":prompt,"cwd":path});
        let hook = run(&["hook", ".", "--auto"], event.to_string().as_bytes());
        let context = hook["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(context.contains(expected), "{context}");
    }
    fs::write(
        repo.0.join("unbound.ts"),
        "export class Seen {}\nexport { Missing };",
    )
    .unwrap();
    let impact = run(&["changes", ".", "--cycles"], b"bad.ts\0unbound.ts\0a.ts\0");
    assert_eq!(
        impact["unknownFiles"],
        serde_json::json!(["bad.ts", "unbound.ts"])
    );
    assert_eq!(
        impact["cycleImpact"][0]["affected"][0]["basis"],
        "static syntax only"
    );
    let before = fs::read(repo.output()).unwrap();
    let mut invalid: serde_json::Value = serde_json::from_slice(&before).unwrap();
    invalid["metadata"]["sourceIndex"]["cycles"][0]["groups"] = serde_json::json!([]);
    assert!(SystemGraph::from_json(&invalid.to_string()).is_err());
    fs::write(repo.0.join("b.ts"), "export class BModule {}").unwrap();
    let diff = run(&["cycle-diff", "."], &before);
    assert_eq!(
        diff["layers"][0]["noLongerObserved"]["groups"][0]["size"],
        2
    );
}

#[test]
fn cycles_in_an_inherited_project_show_only_written_matches() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"extends":"./unavailable.json","include":["src/**/*.ts"]}"#,
    )
    .unwrap();
    fs::create_dir(repo.0.join("src")).unwrap();
    fs::write(repo.0.join("outside.ts"),"import {Module,forwardRef} from '@nestjs/common'; @Module({imports:[forwardRef(()=>YModule)]}) class XModule{}; @Module({imports:[XModule]}) class YModule{}").unwrap();
    for (a, b, expr) in [("A", "B", "forwardRef(()=>BModule)"), ("B", "A", "AModule")] {
        fs::write(repo.0.join(format!("src/{a}.module.ts")),format!("import {{Module,forwardRef}} from '@nestjs/common';\nimport {{{b}Module}} from './{b}.module';\n@Module({{imports:[{expr}]}}) export class {a}Module {{}}")).unwrap();
    }
    let result = cli(&["analyze", path, "--cycles"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let g = repo.graph();
    let layers = g
        .metadata
        .source_index
        .as_ref()
        .unwrap()
        .cycles
        .as_ref()
        .unwrap();
    for l in &layers[..2] {
        assert_eq!(l.groups.len(), 1, "{l:?}");
        assert!(l.links.iter().all(|e| e.detail.starts_with("written ")));
        assert!(l.basis().starts_with("candidate"));
        assert!(
            l.gaps
                .iter()
                .any(|g| g.reason.contains("UnsupportedConfig"))
        );
    }
    assert!(
        g.edges
            .iter()
            .all(|e| e.kind != codebasecanvas_analyzer::EdgeKind::DependsOn)
    );
}

#[test]
fn written_cycle_separates_binding_limits_from_missing_imports() {
    use std::io::Write;
    use std::process::Stdio;
    let repo = Repo::new();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"extends":"../outside.json"}"#,
    )
    .unwrap();
    fs::write(
        repo.0.join("a.ts"),
        "import './b'; import './c';\nimport './missing';",
    )
    .unwrap();
    fs::write(repo.0.join("b.ts"), "import './a';").unwrap();
    fs::write(repo.0.join("c.ts"), "export {};").unwrap();
    let overview = cli(&["mermaid", repo.0.to_str().unwrap(), "--view", "cycles"]);
    assert!(overview.status.success());
    let diagram = String::from_utf8(overview.stdout).unwrap();
    for expected in [
        "a.ts:2",
        "./missing",
        "UNKNOWN binding",
        "distinct file:line locations = 2",
        "a.ts:1",
    ] {
        assert!(diagram.contains(expected), "{expected} in {diagram}");
    }
    let event = serde_json::json!({"hook_event_name":"UserPromptSubmit","prompt":"a.ts からの最短循環は？","cwd":repo.0});
    let mut proc = Command::new(env!("CARGO_BIN_EXE_codebasecanvas"))
        .current_dir(&repo.0)
        .args(["hook", ".", "--auto"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    proc.stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let result = proc.wait_with_output().unwrap();
    assert!(result.status.success());
    let hook: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let ctx = hook["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    for expected in [
        "written import ./b L1",
        "a.ts:2",
        "./missing",
        "UNKNOWN binding",
        "a.ts:1",
        "tsconfig.json:1",
    ] {
        assert!(ctx.contains(expected), "{expected} in {ctx}");
    }
}

#[test]
fn cycles_distinguish_nested_source_from_build_artifacts() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    for dir in [
        "build",
        "src/build",
        "src/domain/build",
        "src/domain/build/generated",
        "src/domain/cache/build",
        "src/other/build",
        "src/nested/build",
    ] {
        fs::create_dir_all(repo.0.join(dir)).unwrap();
        fs::write(repo.0.join(dir).join("file.ts"), "import '../entry';").unwrap();
    }
    fs::write(repo.0.join("src/nested/tsconfig.json"), "{}").unwrap();
    fs::write(repo.0.join("src/domain/entry.ts"), "import './build/file';").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(repo.0.join("build"), repo.0.join("src/domain/build/link")).unwrap();
    #[cfg(unix)]
    {
        // A visit to an excluded directory would report a broken symlink.
        for name in [
            "src/nested/build",
            "src/other/build",
            "src/domain/cache/build",
        ] {
            std::os::unix::fs::symlink("missing", repo.0.join(name).join("unused.ts")).unwrap();
        }
    }
    let config = repo.0.join("tsconfig.json");
    let cycle = || {
        let result = cli(&["analyze", path, "--cycles"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let graph = repo.graph();
        assert!(
            !graph
                .diagnostics
                .iter()
                .any(|d| d.code == "DISCOVERY_UNRESOLVED_SYMLINK")
        );
        graph
            .metadata
            .source_index
            .unwrap()
            .cycles
            .unwrap()
            .remove(0)
    };
    for settings in [
        r#"{}"#,
        r#"{"compilerOptions":{"outDir":"src/domain/build"}}"#,
        r#"{"extends":"./unknown","compilerOptions":{"outDir":"dist"}}"#,
    ] {
        fs::write(&config, settings).unwrap();
        assert!(cycle().groups.is_empty());
    }
    fs::write(
        &config,
        r#"{"compilerOptions":{"outDir":"./dist"},"exclude":["src/other"]}"#,
    )
    .unwrap();
    assert!(repo.run().status.success());
    assert!(
        repo.graph()
            .metadata
            .source_index
            .unwrap()
            .files
            .iter()
            .all(|f| !f.file.contains("build/"))
    );
    let files = cycle();
    assert_eq!(
        files.vertices,
        vec!["src/domain/build/file.ts", "src/domain/entry.ts"]
    );
    assert_eq!(files.groups, vec![vec![0, 1]]);
    fs::create_dir(repo.0.join("src/domain/build/sub")).unwrap();
    fs::write(
        repo.0.join("src/domain/build/sub/only.ts"),
        "export const v=1;",
    )
    .unwrap();
    for pattern in [
        "src/domain/build/sub/**/*.ts",
        "src/domain/build/sub/only.ts",
    ] {
        fs::write(
            &config,
            serde_json::json!({"compilerOptions":{"outDir":"dist"},"include":[pattern]})
                .to_string(),
        )
        .unwrap();
        assert_eq!(
            cycle().vertices,
            vec!["src/domain/build/sub/only.ts", "src/domain/entry.ts"]
        );
    }
}

#[test]
fn cycles_node_extensions_retain_literals_without_promoting_bindings() {
    let repo = Repo::new();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"moduleResolution":"NodeNext"},"exclude":["other"]}"#,
    )
    .unwrap();
    fs::create_dir(repo.0.join("other")).unwrap();
    fs::write(repo.0.join("other/b.ts"), "export class BModule {}").unwrap();
    fs::write(repo.0.join("a.ts"),"import {Module} from '@nestjs/common';\nimport {BModule} from './b.js';\nimport './other/b.js';\n@Module({imports:[BModule]}) export class AModule {}").unwrap();
    fs::write(repo.0.join("b.ts"),"import {Module,forwardRef} from '@nestjs/common';\nimport {AModule} from './a.js';\n@Module({imports:[forwardRef(()=>AModule)]}) export class BModule {}").unwrap();
    let layers = || {
        let result = cli(&["analyze", path, "--cycles"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let graph = repo.graph();
        assert!(
            graph
                .edges
                .iter()
                .all(|e| e.kind != codebasecanvas_analyzer::EdgeKind::DependsOn)
        );
        graph.metadata.source_index.unwrap().cycles.unwrap()
    };
    let data = layers();
    assert_eq!(data[0].links.len(), 2);
    assert_eq!(data[0].links[0].detail, "written import ./b.js");
    for layer in &data[..2] {
        assert_eq!(layer.groups.len(), 1);
        assert!(layer.basis().starts_with("candidate"));
    }
    fs::write(
        repo.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"module":"CommonJS","outDir":"dist"},"exclude":["other"]}"#,
    )
    .unwrap();
    assert_eq!(layers()[..2], data[..2]);
    let impact = cli(&[
        "mermaid",
        path,
        "--view",
        "cycle-impact",
        "--focus",
        "a.ts -> b.ts",
    ]);
    assert!(
        String::from_utf8_lossy(&impact.stdout).contains("Step 1 reaches b.ts - cited at b.ts:2")
    );
    for ambiguous in ["b.js", "b.d.ts", "b.tsx"] {
        let candidate = repo.0.join(ambiguous);
        fs::write(&candidate, "export class BModule {}").unwrap();
        assert!(layers()[..2].iter().all(|l| l.groups.is_empty()));
        fs::remove_file(candidate).unwrap();
    }
    #[cfg(unix)]
    {
        fs::rename(repo.0.join("b.ts"), repo.0.join("b.tsx")).unwrap();
        fs::write(repo.0.join("alias.ts"), "export class BModule {}").unwrap();
        std::os::unix::fs::symlink("alias.ts", repo.0.join("b.ts")).unwrap();
        assert!(layers()[..2].iter().all(|l| l.groups.is_empty()));
    }
}
