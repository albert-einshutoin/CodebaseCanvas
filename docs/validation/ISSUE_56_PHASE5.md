# Issue #56 phase5 — 選んだ関係を両端とともに読み、元の探索へ戻る

2026-10-25。phase4の完成状態を保全し、Webに明示操作による一時的な関係図を追加した。通常のModule/Flowで関係を選び、`View this relation with both endpoints` を押すと、同じcanonical relation一件とその両端だけを表示する。`Inspect selected relation evidence` から根拠と実loopback sourceを読み、`Return to diagram` で同じ関係図、`Return to Module/Flow exploration` で元の探索へ戻る。

これは#56 phase5限定のローカル成果であり、#56全体や#30の完了を意味しない。Analyzer/schema/source helper、依存/lockfile、build/CI設定、Cursor設定は変更していない。固定対象sourceの再取得・再解析・アプリ実行もしていない。

## 表示と状態の契約

関係を選択しただけでは通常図のscope/pageを変えず、24 nodes / 48 relations上限を維持する。新しい図は既存FlowViewを再利用し、cached canonical edge indexから一件とuniqueな端点を参照する。自己辺は一node。周辺関係・推測・全repo走査は追加しない。`Selected endpoints` は表示上のまとめで、Module所属の主張ではない。text alternativeには記録された複数membershipとmethod/endpointのlexical ownerを表示し、membershipのないModule自体は `Module declaration` とする。

追加のframe stateは起点relation ID一件だけ。現在の選択は既存のmode別edge IDを使い、履歴stackや第三のtop-level modeを作らない。元のModule/Flowはmountedのままhiddenにし、query/filter、scope/page、HTTP entry、展開、cameraを保つ。一時図で別の関係を選んでも、戻る先の起点は変更しない。

| 操作 | 結果 |
| --- | --- |
| sourceからReturn | 同じ一時関係図とcameraに戻り、SVGへfocus |
| 元探索へReturn | 起点relation、元の探索state/cameraを復帰し、元のViewボタンへfocus |
| Clear | 一時図と選択を終了し、古い関係を復活させない |
| endpointへの明示navigate | 一時図を終了し、既存navigateを実行 |
| mode切替 | 起点modeの選択を戻して一時図を終了し、指定modeへ移る |
| graph reimport | frame、選択、source previewをreset |

sourceのselection keyに一時図の開閉を含め、既存のcancel/close経路で古いpreviewを閉じる。source helperやpermissionの契約は変更していない。

## 変更前に固定した課題

`tasks.json` と `preplan.md` を実装前にSHA付きで固定した。Vendure commit `aba3e9c45baf056bb7656532a2511b3f42ae35b5` の852 sources、3,924 nodes / 13,060 relations / 5,774 diagnostics（error13）の部分解析graph、小規模実repoの35 sources・164 nodes / 385 relations、既存fixtureの57 nodes / 90 relationsを使用した。部分解析を全体の正しさや実行時の事実へ拡張しない。

- OrderService page5/6のConfigService `injects` / nestjs160は相手がpage外。HistoryService `injects` / nestjs173は両端がpage内だが、94候補中zero-based64（65件目）で48件上限外。このedgeを成功後に差し替えていない。
- 描画中のListQueryBuilder `imports` / resolver171と、小規模ArticleController→ArticleService `injects` / nestjs20を区別。token要求をimport3、route24/handler25、runtime実装解決やcallへ置き換えない。
- AdminApiModule→DataImportModuleの `depends_on` / nestjs214と `imports` / resolver214、ApiKeyTranslation→ApiKey `imports`13と逆向き91、GraphqlValueTransformer.deepMergeChildren自己 `calls`227を固定。
- fixtureのUsersService→find(static8/instance9)は `contains` によるlexical ownership。AuthModule/UsersModuleのshared membershipsとowner UsersServiceを保ち、callや単一所属を捏造しない。
- FlowではPOST /auth/login entry、AuthService展開、TokenRepository `injects`6の選択を持つ状態から往復。関係切替、clear、mode切替、reimportでの非復活も確認。

## 実画面と応答

通常1440×900、狭幅390×844で検証した。Apple M4 / 32GiB / Darwin27.0.0、Node24.22.1、pnpm11.8.0、Playwright Chromium153.0.8010.12。実IABで代表3関係を両幅で読み、160/173/171/20行の実sourceへ往復した。Flowではsource6から戻った後、元camera文字列、query、entry/展開、Viewボタンfocusを確認した。static8→instance9の関係切替と元staticへの復帰、shared membershipも操作確認した。

通常幅・390pxとも関係図の両端名、選択線、矢印頭、関係名を読める。390pxの根拠file/lineは縦方向に移動して読む。端点名の切れ、横overflowは0。主要試行と補助課題の最小実効node fontは12.91pxだった。1440→390への途中resizeでは初回に文字が小さくなる問題を実IABで発見し、一時関係図だけresize時にrefitするよう修正した。通常探索のcamera保持は維持した。

測定は代表Module（大きいConfig160）とFlow（fixture token6）×両幅×2回の8試行・32操作。操作直前から期待する表示/focus/cameraと2 RAFまでで、automation overheadを含む。2値の中央値は平均であり統計的な一般性能を示さない。初回・遅い値を除外していない。

| 起点 / 幅 | 関係図を開く 中央値/最大ms | source 中央値/最大ms | 同じ図へReturn 中央値/最大ms | 元探索へReturn 中央値/最大ms |
| --- | ---: | ---: | ---: | ---: |
| Module / 1440 | 106.8 / 110.9 | 130.3 / 131.0 | 67.2 / 67.5 | 99.3 / 99.3 |
| Module / 390 | 111.7 / 118.6 | 130.9 / 131.5 | 68.3 / 68.5 | 99.0 / 99.3 |
| Flow / 1440 | 45.7 / 53.9 | 94.9 / 95.2 | 64.0 / 64.3 | 65.8 / 66.1 |
| Flow / 390 | 146.5 / 154.3 | 94.7 / 94.9 | 63.5 / 63.7 | 66.1 / 66.1 |

全32操作が事前予算の中央値500ms / 最大1,000ms（source最大2,000ms）以内。ほか10課題×両幅の20チェックは到達性・方向・source・復帰の補助検証であり、主要性能比較には含めない。この計28runはfailure/page error/外部requestが0。測定buildは `measurement-assets.json` に固定した。その後のModule表示文言だけの修正は、最終buildで別kind2件×両幅の4チェックを行い成功した。前の数値を最終assetの再測定値とは扱わない。

## 回帰確認と失敗記録

- 新しい投影unitとModule/Flow往復E2Eは実装前にFAILを確認。projection、geometry、state、source、mode/reimportの既存方式で検証した。
- `pnpm web:test`: 257成功。`pnpm web:typecheck`: 成功。`pnpm web:build`: 生成Static Assets検査を含め成功。
- `CBC_E2E_GRAPH_PATH=<既存fixture graph> pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts navigation.e2e.ts flow-view.e2e.ts source-inspection.e2e.ts --output=<外部test-results>`: 21成功・2失敗。追加testがFlowには存在しないDependency focus controlsを仮定したため、Moduleのときだけ検証するよう訂正。そのFlow2件だけ再実行し成功、計23関連ケースを確認した。
- 初期の390px Module camera比較は浮動小数点の約1e-13差で失敗した。既存方式に合わせ数値許容1e-8で比較し成功。性能予算や描画要件は緩めていない。
- resizeのfont不足は修正前に回帰チェックFAIL、修正後にPASS。初期の失敗画像とログを残した。`regression-green.log` という初期名のログにも3成功/1失敗が含まれるため、名称から成功を推定しない。
- `pnpm audit --json`: exit0、全severity0。過去phaseの限定Undici override/lockfileは変更していない。
- 完全CI、hosted CI、Rust全検証は未実施。今回のWeb変更に関係する検証を選び、無関係な全matrixへ拡張していない。

再実行には既存固定graph、build済みWeb、明示rootで起動した既存local-source、Playwright Chromiumが必要。性能/補助driverは証拠rootの `check.mjs`、Module文言限定driverは `module-label-check.mjs`。private session URLはローカル0600ファイルから読むため共有資料へ含めない。現在の環境では下記の外部volumeを接続し、`TMPDIR=$WORKSPACE/.codebasecanvas-phase5/tmp` を付ける。

## 独立評価と保全

ユーザー指定のgpt-5.6-sol medium reviewer一名がbefore画像のみで回答を固定し、続いてafter14画像のみで回答を固定した。beforeでは図中の両端と線の照合ができず、390pxの一部では根拠も画面外だった。afterでは代表3関係の両端・方向・選択線を両幅で読め、file/lineはdesktopと専用390px evidence画像で対応付けた。unknownと省略、token要求とruntime事実、shared membershipとlexical ownerも区別した。静止画のみではsource操作や復帰の成功は断定していない。固定回答後のsource照合に不一致はなく、今回差分と本記録の最終判定はAPPROVE / ALLOW、未解消P1/P2は0件。`reviewer/source-comparison.md` と `reviewer/final-review.md` に保存した。指摘修正roundは発生していない。

証拠rootは `$CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-phase5`。`start-binding.json` と `before/` にphase4完成46ファイルを保存した。`phase5-code.patch` はそのbaselineに対する8コード/テストファイルだけの差分。`tasks.json`、`preplan.md`、`raw-after.json`、`summary.json`、`actual-state.json`、`screens-before/`、`screens-after/`、`reviewer/` に契約、生値、失敗、実画面、独立評価を保存する。最終の入力・旧成果・配信assetとのbytes/SHA照合は `final-artifact-binding.json` を正本とする。

最終照合ではbaseline46中38ファイルが不変で、変更は上記8ファイルと新規の本記録に限定された。旧証拠・固定入力1,171件の不一致は0、原checkoutは既定HEADのままclean。配信index/JS/CSSの3 assetsはlocal buildのbytes/SHAと一致した。測定時assetのreceiptは別に保全し、最終assetと混同しない。

途中で内蔵diskのENOSPCが発生し、現在checkoutの生成targetだけを外部volumeの `$WORKSPACE/.codebasecanvas-phase5/target` へコピーした。8,488ファイル・1,267,463,232 bytesのSHA/mode一致を確認してから、既存のignored `target/` 内のdebug/tmpをsymlinkにした。source、Cargo/build/CI設定、.gitignore、旧checkout/旧成果は変更していない。phase5の生成画像/test-resultsも同volumeへ移し、証拠rootの論理パスはsymlinkで維持した。記録は `target-relocation.json`。これら生成cache/画像の利用には外部volumeの接続が必要。

人間評価は0/NOT_RUN、#30はNOT_EVALUATED。Companion Stop Review Gateは既存disabledのためNOT_RUNで、成功とは主張しない。本結果はAgentによる技術的評価と固定入力のローカル動作確認であり、人間初見の速度・認知負荷・価値、大規模一般保証、release GOやproduction動作の証明ではない。Cursor実アプリ位置確認・設定/login修復、commit/push/PR/merge/release/deploy/Issue更新は実施していない。
