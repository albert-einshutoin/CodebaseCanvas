# Issue #56 phase 3 — bounded navigation の固定入力検証

2026-10-25。今回の実装は、完全一致する declaration が検索の50件上限から落ちる問題の修正だけ。`OrderService` の84候補では method が先に50件を占め、Service自身が表示されなかった。literal検索・総件数・50件上限・同順位のcanonical順を維持し、完全一致を先に表示する。Analyzer、schema、依存、CI、source helper は変更していない。

## 入力と事前条件

大きい入力は [Vendure の固定commit](https://github.com/vendure-ecommerce/vendure/tree/aba3e9c45baf056bb7656532a2511b3f42ae35b5) の `packages/core/src`。852 TS/TSX と root/core の package.json・tsconfig.json、計856ファイルを Git tree から選び、各blob SHA・bytesを照合して取得した。約4.56MBのsource/configのみ。対象アプリの依存install、lifecycle、実行、server、DB、submodule、LFSは使用していない。Analyzerは既存debug binaryで一度実行し、29,858,339-byte graph、3,924 nodes／13,060 relations／5,774 diagnosticsを得た。13 error diagnosticsを含む部分解析であり、全monorepoやGraphQL/TypeORMの完全解析ではない。graph SHA256: `581a40fc8a4d5562564f6f6a7a21496fbc778f02e99cef507b3b66e7f554d4cb`。

比較入力は既存の小規模NestJS実repo（35 sources、164 nodes／385 relations、overview 5 modules）と既存回帰fixture（57 nodes／90 relations、6 modules）。source、graph、手定義oracleを変更していない。VendureのOrderServiceは80直接method、117 scope candidates／143隣接relations。page5は表示前94 relationsとなり、24 nodes／48 relationsの上限を実際に越える。

計測前にsourceを読み、課題・正解・許容値を `preplan.md` とSHAで固定した。対象は、OrderServiceの初回page外 `transitionToState`（1324–1355）、constructorのConfigService token要求（160）、Logger.debugのinstance（181–183）とstatic（201–203）、範囲外検索とbreadcrumb、共有UsersServiceの2所属と同名method、Articleのroute宣言24／handler25／inject evidence20。省略とunknown、declarationとevidenceを区別する。

事前課題のConfigServiceを「範囲外」とした仮定は、page4にその関連nodeが既にある実画面で訂正した。既存scope内の選択がscopeを変えないことを残し、範囲外課題にはCollectionService（collection.service.ts:123）を追加してから、その課題を測定した。元の試行・訂正理由は `task-amendment-1.md` に保存し、予算は変更していない。

## 方法と結果

Apple M4／32GiB／Darwin27.0.0、Node24.22.1、pnpm11.8.0、Playwright Chromium153.0.8010.12。1440×900と390×844、production build、local helper、serial操作。各入力・幅で初回＋反復5回、前後各36試行。cache purgeはせず、失敗・遅い試行も保存した。median/min/maxは反復5回、最大は初回込み。1試行に複数page/source操作がある指標は、その試行内最大値を既存 `repeatStats` helperへ渡す。

importはFile handlerのUserTiming `import_start` から、observableなbounded SVG表示を確認し2 RAFを経た時点まで。validationは既存marks。旧Cytoscapeのlayout/render marksはSVG測定に流用していない。操作はlocator action直前から期待する表示/focus＋2 RAFまでで、automation overheadを含む。sourceはloopback readを含み、Cursorは起動していない。

事前の環境限定予算は、import中央値5,000ms／全試行最大10,000ms、validation中央値1,000ms、主要操作中央値500ms／最大1,000ms（source preview最大2,000ms）。閾値の緩和はしていない。

| 入力 / 幅 | import修正前 中央値 / 最大 ms | 修正後 中央値 / 最大 ms | 修正後主要操作 最大 ms |
| --- | ---: | ---: | ---: |
| Vendure / 1440 | 544.3 / 565.7 | 544.7 / 631.6 | 118.2 |
| Vendure / 390 | 541.3 / 564.1 | 527.1 / 544.8 | 134.0 |
| small real / 1440 | 60.2 / 73.3 | 64.3 / 72.5 | 101.1 |
| small real / 390 | 61.6 / 64.0 | 62.6 / 98.8 | 99.9 |
| fixture / 1440 | 45.2 / 57.8 | 55.0 / 61.3 | 100.0 |
| fixture / 390 | 59.9 / 62.0 | 60.6 / 65.7 | 99.9 |

修正前の正式36試行は検索欠落12件（大きい入力の両幅全試行）、修正後36試行は課題失敗0、budget超過0、page error0、外部request0。存在しなかった完全一致targetの選択時間を、修正前後の速度改善として比較しない。準備段階のURL不一致、同名targetのdriver誤指定、単一helperのclient競合・残存lease、課題の範囲内/外誤認も別raw/logとして残した。

各試行で24/48以内、横overflow0、scope/page/selection/focusと保存cameraの復帰、同じSVG instanceを確認。別の局所DOMチェックでも、両幅でpage1→5を通じOrderService anchorとSVGの同一DOMを保持し、text alternativeに48 directed relationsが表示されることを確認した。戻った選択ラベルの実効fontは最小約12.92px。計測sampleのDOM最大は修正後1,742。全143関係と80直接methodを持つOrderServiceのDetailsを開いた実IABでは5,691 elements、横overflow0だった。DOM数だけで可読性成功とはしていない。

実IABでも通常幅・390pxでFile入力、ページ外method、共有所属、static/instance、declaration/evidenceのsource行とReturnを操作した。密な図ではrelation labelが重なり、全relationを同時に読む用途には制限がある。個別の対象はDetailsとcanonical text alternativeで確認する。今回の選択対象の識別不能・誤選択・復帰不能は確認されなかった。

## 独立レビューと検証

Sol mediumの独立reviewer1名が、まず指定した実IABの図・Details・unknown画像だけでQ1–Q5の回答を固定し、その後sourceを照合した。構造、対象位置、static/instance、unknownと省略の区別はsourceと整合。ConfigService evidenceは初回に隣接liへの誤帰属と不明回答があり、同一liとsource preview160を照合して訂正された。初回回答は上書きしていない。密な図・長いDetailsと画像の切り取りによる読解上の制限として残す。Agentの読解結果を人間初見UX合格には換算しない。

対象検証:

- 最小回帰テストで、60 methodと完全一致ownerがある入力を追加。修正前FAIL、修正後PASS。literal・cap・stable順・入力不変も既存テストで確認。
- `pnpm web:typecheck` 成功、`pnpm web:test` 254成功。
- `pnpm web:build` 成功（生成Static Assets検査を含む）。
- `CBC_E2E_GRAPH_PATH=<既存fixture graph> pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts navigation.e2e.ts flow-view.e2e.ts source-inspection.e2e.ts`: 17成功。
- `pnpm audit --json`: exit0、全severity0。既存のminiflare向けUndici7.30.1限定overrideとlockfileは維持。
- 今回だけのコード差分に独立reviewerの具体P1/P2指摘なし。最終doc照合はreviewer記録を参照。

通常のUI変更と計測に限定し、全Rust／完全CI／hosted CIは再実行していない。既存v4・依存解消成果の35ファイルを開始時に全hash照合・コピーし、今回の差分はcanvasView.ts、canvasView.test.ts、本記録だけ。前段の成果を取り消さない。最終bindingで35中33ファイルの不変、意図したコード2ファイルのみの変更、旧保全140件・v3の24ファイル・取得source/config856件のhash不一致0を確認した。原checkoutは既定HEADのままclean。配信JS/CSSとlocal buildのbytes/SHAも一致した。

## 証拠と再現

証拠root: `$CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-phase3`。

- `start-binding.json`、`before/`、`phase3-code.patch`: 開始状態と今回差分。
- `acquire.mjs`、`input-binding.json`、`analysis-binding.json`: source-only取得、commit/blob/graph固定。
- `preplan.md`＋SHA、`task-amendment-1.md`、`harness-notes.md`: 事前予算と訂正履歴。
- `measure.mjs before|after`、`raw-before.json`、`raw-after.json`、`summary.json`: 前後の全生値・失敗、既存helper集計。再実行には同じ明示rootに対するlocal-source helper3本とprivate session URLが必要。session URLを共有資料へ含めない。
- `screens-before/`、`screens-after/`: 既存入力と大きい入力の画面。`actual-extra.json`、`retained-dom.json`: DOMとretained identityの補助チェック。
- `reviewer/screen-answers.md`、`source-comparison.md`、`final-code-review.md`: 回答固定→source照合→今回最終レビュー。
- `assets-before.json`、`final-artifact-binding.json`: build/served assets、入力・旧成果・最終差分のbytes/SHA保全。

このphase3の固定入力・環境に対する測定と局所修正の記録である。#56全体完了、大規模repo一般保証、正式人間評価、#30、merge、release、deploy、productionの判定はしない。正式人間評価0名／NOT_RUN、#30 NOT_EVALUATED、CompanionはdisabledのためNOT_RUN。Cursorの実アプリ位置確認・login/profile修復は実施しておらず、前段の証拠を今回の再検証として使わない。commit/push/PR/Issue更新は実施していない。
