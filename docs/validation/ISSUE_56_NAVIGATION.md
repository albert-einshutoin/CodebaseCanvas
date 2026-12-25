# Issue #56 navigation phase 1 — local validation

2026-10-25 JST。対象は overview → Module → Component → Method/Endpoint → 既存Detailsのsource evidence とbreadcrumb復帰。#56全体の完了ではない。

## Baseline and isolation

- 元checkout `$WORKSPACE/codebasecanvas` は `cd04fc78c894175937fa9831901a0195b5141a0f` / cleanを維持。
- v2 `$CODEX_HOME/worktrees/issue-68-io-flow/codebasecanvas` は HEAD `7107a6ae7a423b7a2b85b4c0b087143a73abb42f` と13ファイルの未commit差分。編集せず、source/test/docsをv3専用managed worktreeへ引き継いだ。
- v3 `$CODEX_HOME/worktrees/issue-56-navigation/codebasecanvas` は同HEADのdetached checkout。branch/commit/push/PR/merge/release/deploy/Issue更新は行っていない。
- 証拠root: `$CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-v3/`。`baseline-before.json` / `baseline-after.json` に13ファイルの一覧・bytes・SHA256・継承一致を記録。`baseline-source/` と `v2-baseline.patch` で未追跡の必要sourceを含め再現可能。生成物・依存・秘密情報・入力repoは継承対象に含めていない。

## Behavior and source comparison

実repoは固定した `lujakob/nestjs-realworld-example-app` / `c1c2cc4e448b279ff083272df1ac50d20c3304fa`。sourceとgraphは `issue-68/run-20261024/input/`、fixtureは同runの `fixture/`。これらのsource/oracle/graphを変更せず、アプリ・DB・依存scriptも起動しない。

| Check | Observed result |
| --- | --- |
| Real overview | 従来105 displayed nodesから5 Module / 14 canonical relationsへ。ApplicationModule→Article/User/Profile/Tagは `src/app.module.ts:10–23` の静的importに対応。省略159 nodes / 371 relationsとsnapshot116 diagnosticsを保持 |
| ArticleModule | ControllerとServiceの登録を表示。UserModuleを所有componentにしない。`article.module.ts:12–19` と一致し、DetailsにはUserModule依存と未対応Module診断が残る |
| ArticleController | 直接のmethod/endpointと直関係だけの最大24ノード表示。ページ切替で残りのscope候補へ進む。`GET /articles` のDetailsは宣言24行とfindAll、注入先callのunknownを保持 |
| Profile search | scope外への明示移動で現在のscopeを変更し、breadcrumbからArticleControllerの選択へ戻る |
| Shared fixture | UsersServiceは1 canonical node、AuthModuleとUsersModuleの2所属。static/instance findを区別し、chooseのunknownを保持 |
| Flow | 受入済み connected SVG、実repoのArticleController展開24 nodes / 37 relationsを保持。Module側のscope/selectionとFlowのentry/expansion/selectionを独立して復帰 |
| Geometry and keyboard | overview・dense component・dense Flowの実SVG pathを2単位間隔でsampleし、非端点node内側8px矩形との交差0。390×844でDetailsへfocus、Returnで選択nodeへfocus、横overflowなし |

`real-journey.mjs` / `real-journey.json` は最初の候補、`real-journey-state-fix.mjs` / `state-fix/real-journey.json` は状態修正後の再現・画像・観測値。`before-real-overview.png` と `after-*.png` は同一入力・1280×720、narrow画像は390×844。親の独立したsource-first課題と評価は隣の `issue-56/evaluator-20261025/` に分離する。

## Commands and targeted validation

前提: Node 24.22.1 / pnpm 11.8.0、既存Chromium、ローカル固定graph。v3 rootで依存を `pnpm install --frozen-lockfile --ignore-scripts` で準備。lockfileや依存versionは変更していない。

```sh
pnpm web:test
pnpm web:typecheck
pnpm web:build
CBC_E2E_GRAPH_PATH=$CODEX_HOME/validation-evidence/codebasecanvas/issue-68/run-20261024/fixture/.codebasecanvas/graph.json pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts navigation.e2e.ts flow-view.e2e.ts current-output.e2e.ts
node $CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-v3/real-journey-focus-design.mjs
```

Web unit **15 files / 253件成功**、typecheck/build成功。保存済み状態修正時の関連E2E12件、親指摘対応の途中assetでは16件が成功した。最終の共有focus設計assetでは、変更の逆依存であるnavigation / FlowのChromium E2E **11件成功**、実repo/fixture journey成功。E2Eは今回の固定保存graphをFile入力した証拠であり、今回Rust CLIを再build/解析した証拠ではない。Web buildには既存Static Assets検査を含む。新しい通信・pageerrorは実repojourneyで0。完全CI、Rust全検証、hosted CI、#27 benchmarkは今回のUI変更では起動していない。

最初の `red.log` はnavigation投影が未実装の失敗。専門レビューで確認したbreadcrumb viewportの回帰は `state-regressions-red.log` で実際のviewBox不一致を再現。Flow保存testの初回timeoutはlabel locator、後の極小viewBox差は浮動小数文字列比較のtest harness問題で、製品の追加不具合と区別する。combobox locatorと数値epsilon比較に修正した。Copy Contextの初回assertion誤り、型の初期不整合、並行E2Eの4186競合も保存logに残し、製品の解析欠落へ読み替えない。

## Review and completion boundary

指定 `gpt-5.6-sol` / mediumの専門Agent 1件はTypeScript/stateに限定。round1はP2 2件でBLOCK、保存済みFlowの上書きとbreadcrumb focusによるcamera上書きを一括修正。最終再レビューは **ALLOW / その2件の指摘範囲に残存P1/P2なし**。`state-review-round1.md` / `state-review-final.md` に根拠を保存。

独立の親評価は第1回P2 3件（訪問履歴の所属誤読、endpoint選択時の縮小、狭幅Returnの遮蔽）。第2回で前2件は受入。focusの再修正が2巡となったため、Appでheader位置を補正する処理を止め、pointer / keyboard / Return / Backの共有設計へ整理した。`focus-design.md` のとおりReturn requestを描画側へ渡し、camera commitと最終DOM測定をlayout effectで処理する。タイマー・個別node座標patchは使わない。最終対象検証11件は成功。親は最新assetを実画面で再評価し、**ACCEPT / #56第1フェーズの図評価に未解消P1/P2なし** とした。親のaccepted-*.json/.jpg/.txtに、fixture/realの初回pointer選択、static findの名前とfocus枠の全体可視（top404.35 / bottom491.83、toolbar bottom52.125）、GET /articlesの205.02×87.58pxでの可読性とsource24・handler findAll、Backのcamera/選択/focus復元、ProfileModule所属と訪問履歴の分離を記録。親の最終報告は隣の `evaluator-20261025/review-final.md`。

Companion Stop Review Gateは **NOT_RUN**。現在の `companion-status.json` で `stopReviewGate: false` を確認。設定やmodelは変更せず、専門AgentのALLOWをCompanion成功へ読み替えない。

ローカルpreview: `http://127.0.0.1:5202/`。最新は JS `index-CuYF856I.js` / CSS `index-BIWU_zAq.css`。build後は当該previewを再起動する（既存Vite/Cloudflare previewは起動時のasset inventoryを保持する）。再起動commandは `pnpm --filter @codebasecanvas/web exec vite preview --host 127.0.0.1 --port 5202 --strictPort`。最終source・入力・assetとserved bytesは証拠rootの `final-artifact-binding.json`。途中候補は `focus-design-binding.json` に分離。最新画像・実測は `focus-design/`、再現は `real-journey-focus-design.mjs`、検証logは `e2e-focus-design.log` / `web-test-focus-design.log` / `typecheck-focus-design.log` / `build-focus-design.log`。

既存のModule/DI未解決、injected-receiver callとrequest→DBを描けない解析限界を維持。新しい推定edgeはない。source preview、local source server/bridge、IDE protocol/command、repository root許可は後続フェーズへ分ける。人間評価 **NOT_RUN / 0人**、#30 **NOT_EVALUATED**、未commit/local。親の今回受入と最終セルフレビュー・bindingを完了した後、この限定Goalだけをcompleteにする。#56全体の完了やIssue closeではない。
