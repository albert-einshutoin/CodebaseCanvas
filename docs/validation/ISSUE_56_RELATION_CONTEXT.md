# Issue #56 — 選択した関係のContextをコピーする

2026-10-25。#56のprogressive navigationとCopy Contextを接続する限定フェーズ。選択したcanonical edge一件を、両端・方向・静的意味・entity別根拠・unknown・snapshot情報を保って明示コピーする。#24の既存ノードContextは維持する。#56全体の完了、#30、PoC GOや人間初見評価を意味しない。

## 変更と使い方

Module、Flow、両端だけの一時関係図で関係を選び、Selected relation内の `Copy relation context` を使う。成功文言には関係の両端とkindが出る。ノード選択がなくても使え、古いselectedNodeIdやfromノードへfallbackしない。ノード用 `Copy Context` は別操作として残す。コピーでscope/page/camera/filter/query/Flow entry/展開を変更しない。

既存formatterの検証、quoted graph data/escaping、evidence/diagnosticの順序と上限を再利用する。関係出力はE1とsource/targetのN参照を最初に固定し、自己辺は一実体を共有する。選択edgeの根拠、端点と必要な宣言の根拠、明示owner/Module membershipのsupporting edge根拠を別sectionへ出す。両端のノードContextの連結や近傍の自動展開はしない。membershipの共有とmethodのlexical ownerは別事実である。

完全出力は32,000 Unicode code points以内、固定sectionは各50 items、nodeは端点を含め200件以内。通常の評価対象のcanonical IDを完全に保持するため、関係出力のIDは2,048 points、他のdata fieldは既存の160 pointsへ明示制限する。長いfieldはprefix onlyと表示し、完全値・一意なcanonical identityとは扱わない。mandatoryな向き・意味・snapshot/scope/unknown注意を先に置き、任意行は全体として採否を決め、省略理由と件数を残す。末尾切捨てはしない。既存ノード出力の160-point規則は変更しない。

`injects` は `requested_token` であり、runtime実装やcallではない。confirmedも静的な事実である。diagnostic行数とskipped call sites数、端点診断とedgeへの帰属、unknownと出力/図の省略、zeroと完全性を区別する。実sourceを読んだ後も、snapshot/current source一致は未検証とする。

入力は検証済みgraphのみ。source preview本文、絶対local root、private session URL/token、Cursor profile、任意metadataの丸ごと出力はしない。escapingによる秘密情報除去やprompt injection防止の完全性を主張しない。外部サービス、MCP/LLM、自動説明生成、source uploadは追加していない。

clipboard controller/coordinatorは共有し、拒否時は書込みを試みたものと同一MarkdownをreadOnly textareaへ出す。selection/frame/mode/reimport/source Returnで古い結果表示を破棄する。実行済みOS書込みは取り消せない。Returnではcopy操作だけを再mountし、Detailsのfocus effectを再発火させない。

## 固定入力と課題

入力のpath/bytes/SHAは証拠rootの `inheritance.json.inputs`、選択ID・evidence・source位置は `tasks.json` が正本。以前のsource/graphを再取得・再解析・起動していない。

- Vendure `aba3e9c45baf056bb7656532a2511b3f42ae35b5` 由来の固定copy、3,924 nodes / 13,060 relationsの部分解析。commitは引継ぎのprovenanceで、現在の入力rootにGit metadataはない。今回独立に確認した正本はgraph SHA・固定課題・sourceである。OrderService→ConfigService injects/nestjs160、ListQueryBuilder imports/resolver171、HistoryService injects/nestjs173（48件表示上限外）を両幅で確認。
- 小規模実repoのArticleController→ArticleService injects/nestjs20を両幅で確認。import3やroute/handlerへ置き換えない。
- fixtureのAuthService→TokenRepository injects6をFlow entry/展開つきで両幅確認。UsersService→findのstatic8/instance9とshared membershipを390pxで確認。
- Vendureの同じ両端別kind（Module importのdepends_on/nestjs214とimports/resolver214）、逆向きimports13/91、deepMergeChildren自己calls227を1440pxで確認。

## 実画面・clipboard

担当Agentが実IABの1440×900と390×844で、図→関係選択→一時図→実loopback source→Return→Copy→使い捨てloopback textareaへの実貼付け→元探索を操作した。成功17試行のraw結果は `iab-runs.json`。各試行の実寸はDOMと保存画像で確認した（IAB screenshotはJPEG bytesで、一部の保全名は `.png`）。選択ID・source位置・snapshot注意、同じ関係図へのcamera/focus復帰、元query/camera/focusの保持、貼付け全文一致、横overflow=0を確認。camera差の最大は約5.7e-14で、既存の1e-8許容内。Flow entry/展開も保持した。

clipboard本文と貼付け本文は `clipboard/<task>-<width>.md` と `*-pasted.md`。観測した出力は7,002〜19,320 points。OS clipboardへの書込みとpasteショートカットでの全文一致であり、formatter関数だけの結果とは区別する。

拒否は独立した生成asset copyのwriter一か所だけをrejectへ差し替える最小harnessで確認し、自然なOS拒否とは扱わない。実IAB両幅でmanual出力が正常時の7,711文字と一致し、Tabでtextareaへfocusすると全文選択され、outlineが見え、横overflow=0だった。`manual-iab*.json`、`screens-after/manual-denial-*-focused.png` に保存する。navigator property差替えだけでは期待する拒否にならなかった初期試行は拒否成功と数えない。`harness-notes.md` に区別を残す。

`data:`の貼付け先はブラウザURL policyで拒否された。再試行せず、127.0.0.1だけへbindしscript/connection/formをCSPで禁止するHTTPの空textareaを使った。サーバー側に本文保存・送信処理はない。

## 失敗と修正

- 実装前unitは関係formatter未実装の3 FAIL。E2E初回はpreview同時起動のSQLite readonly起動エラーで、機能FAILではない。
- 初回E2Eのedge中心クリックは他nodeに遮られた。edge-only選択のチェックを実際のkeyboard Enterへ訂正した。
- source ReturnでDetails全体の再mountがfocusを奪う回帰を4ケースで検出。copy controlだけのkey更新へ修正し、Module/Flow×両幅の4ケースを再検証した。
- 390pxの初期cameraをResizeObserver完了前に採取したチェックは、既存方式と同じ2 RAFのlayout準備後に採取して成功。コピー操作のcamera保持条件を緩めていない。
- 文字予算stress testの入力が上限に届かなかったため、JSON/Markdown escapingで実際に長くなる引用符付きrelative fileへ変更。文字理由による省略を検証する。
- 複数IAB tabでviewport設定が貼付けtabへ適用された390pxの3試行を無効として分離保存。`iab-runs-initial-viewport.json` と `invalid-viewport-*` は成功17試行に含めず、実寸390×844で再実施した。
- 独立review round1でrequired copyKeyが既存Detailsテスト4か所に欠落する型エラーを検出。4 callsitesを明示更新し、型検査とDetailsテストを再検証した。

## 検証と独立評価

対象検証は `unit-final-targeted-recheck.log`（Context/clipboard32件）、`node-details-review-fix.log`（Details）、`typecheck-review-fix.log`（型検査）、`build-third.log`（Web build/Static Assets検査）、`e2e-third.log` と `e2e-camera-recheck.log`（新規copy3件と既存source往復4件）、`e2e-source-stale.log`（source Return後の遅延成功/拒否）を参照。ログ内の初期失敗を名前から成功扱いしない。

独立reviewer一名は出力境界とasync stateを含む高リスク評価のため明示指定 `gpt-5.6-sol` medium。図のみの回答（`reviewer/diagram-*.md`）→生成Contextのみの回答（`context-only.md`）を保存して固定し、その後にsource/graph・TypeScript/clipboard/escaping差分を照合する。図だけで見えない390pxのsource位置、runtimeや完全性、現在sourceとの一致を推定しなかった。人間初見評価の代用とはしない。

独立review round1は型エラーP1一件でBLOCK。指摘を修正し、同じreviewerが型検査・関連42 unitを再確認したうえで残りの専門レビューを完了した。`reviewer/source-comparison-final.md` では3 graphのSHA、12課題のfrom/to/edge/evidence、指定source行、12件のMarkdown/貼付けbytesを照合し不一致0。`reviewer/review-round2.md` の最終判定はALLOW、今回範囲の未解消P1/P2は0件。

レビュー確定後の最終 `pnpm run ci` はexit0（`full-local-ci.log`）。frozen/ignore-scriptsのinstall、Chromium準備、Rust build/fmt/clippy/test、Web typecheck・262 tests・build/Static Assets検査、validation helper14 tests、fixture typecheck、CLI→Web E2E32 testsを成功した。Rustには別cloneを要求する既存の `real_repository_probe_is_pinned_and_never_runs_scripts` 1件のignoredがあり、その検証成功は主張しない。E2Eは現在fixtureの使い捨てcopyをCLI解析し、固定実repoのアプリやDBを実行しない。`pnpm audit --json` はexit0、info/low/moderate/high/criticalすべて0（`audit.json`）。hosted CIは未実施。

実画面で使用したindex/JS/CSSを `measured-assets.json` に固定。最終buildと3つの通常helperから配信された計9 asset responsesはbytes/SHAがすべて一致（`final-assets.json`）。拒否harnessの変更assetは通常配信とは区別する。最終のsource差分、入力と旧成果の保全確認は `final-artifact-binding.json` が正本である。

最終保全照合は旧binding内1,395 entriesとv4 source baselineを合わせた1,519 unique pathsで不一致0（`preservation-check.json`）。元checkoutは同じHEADでclean、v4のgit statusも開始時と一致した。今回追加したv5 helper4本と使い捨てpaste serverだけを停止し、IAB一時tabを閉じてviewport overrideを解除した。旧previewへsignalは送っていない。生成cache、失敗試行、証拠は削除していない（`cleanup.json`）。

## 再実行と保全

作業checkoutは `$CODEX_HOME/worktrees/issue-56-relation-context-v5/codebasecanvas`。証拠rootは `$CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-relation-context`。v4 HEAD `7107a6ae7a423b7a2b85b4c0b087143a73abb42f` と未commit39ファイルをmanifest/SHA一致で継承した。`before/`、`baseline-files.json`、`inheritance.json` にbeforeを保全し、今回差分は `relation-context-code.patch` と `task-files.json` で分離する。旧v4、元checkout、旧previewは編集・停止しない。

大きい生成cacheと検証結果は `$WORKSPACE/.codebasecanvas-relation-context-v5`。このvolumeの接続が必要。v5のignored target/debug・tmpだけを同領域へsymlinkし、Cargo/build/CI設定を変更しない。依存installはfrozen lock/ignore-scripts。Analyzer/schema/source helper、IDE設定、依存/lockfile/CI基盤は今回変更していない。

```sh
export TMPDIR=$WORKSPACE/.codebasecanvas-relation-context-v5/tmp
export CARGO_TARGET_DIR=$WORKSPACE/.codebasecanvas-relation-context-v5/target
pnpm --filter @codebasecanvas/web exec vitest run --config vitest.config.ts src/relationContext.test.ts src/context.test.ts src/contextClipboard.test.ts src/nodeDetails.test.ts
pnpm web:typecheck
pnpm web:build
CBC_E2E_GRAPH_PATH=$CODEX_HOME/validation-evidence/codebasecanvas/issue-68/run-20261024/fixture/.codebasecanvas/graph.json pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts relation-context.e2e.ts source-inspection.e2e.ts --output $WORKSPACE/.codebasecanvas-relation-context-v5/evidence/recheck
# 高リスク変更の最終完全検証（専門レビュー確定後に1回実行済み）
pnpm run ci
pnpm audit --json
```

実IABは各入力rootを明示した既存local-sourceとbuilt assetsを使用する。private session URLは0600ログからローカルに読み、共有文書へ載せない。source/graphを対象アプリとして実行しない。

人間評価0/NOT_RUN、#30 NOT_EVALUATED。Companion Stop Review Gateは現設定disabled/NOT_RUNで、独立AgentレビューをCompanion成功とは扱わない。hosted CI、commit/push/PR/merge/release/deploy/Issue更新/closeは未実施。この限定Goalの後に別Issueへ自動継続しない。
