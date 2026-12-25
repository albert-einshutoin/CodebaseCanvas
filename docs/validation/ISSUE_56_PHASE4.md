# Issue #56 phase4 — 密な図の関係選択と根拠の帰属

2026-10-25。phase3と同じVendure coreの固定source/graph、小規模NestJS実repo、既存回帰fixtureを使用した。対象sourceの再取得・再解析・アプリ実行はしていない。今回の変更はWeb内のcanonical relation選択・表示・根拠導線だけ。Analyzer/schema/source helper/依存/lockfile/CI/Cursor設定は変更していない。

## 変更前後

| 課題 | 変更前 | 変更後 |
| --- | --- | --- |
| 密な図でどの関係を読むか | 全captionが重なり、選択は線またはtext alternativeから行う。選択の説明は長いDetails側にある | captionは選択中またはkeyboard focus中の一件を優先。図の前に始点→意味[kind]→終点を表示し、同じ関係のDetailsへ進める |
| page外・48件外の関係 | Detailsに根拠はあるが、その関係自体を選ぶ操作がなく、source Returnは選択nodeへ戻る | 既存Detailsの各rowからcanonical IDで明示選択。非描画なら `Not drawn on this bounded page` と明示し、scope/page・24/48を保つ |
| 隣接するevidenceの帰属 | `Edge evidence` / `Relation evidence` の汎用名で、長いIDや折り返しの間から親rowを追う必要がある | rowの境界、完全な関係名を持つ選択button、同じ関係名を持つevidence見出し・preview名で対応を明示 |
| sourceからの復帰 | relation位置へcenterする経路で、保存cameraを変える | 図内のcanonical relation summaryへfocusを戻し、cameraを保つ。非描画relationでも同じscope/pageに戻る |

新しい関係一覧や別の選択stateは作らず、既存のtext alternative、Details、mode別edge ID、source previewを接続した。方向と意味の説明を共有し、同じ始終点の別kind、逆向き、自己辺、static/instanceを混同しない。endpointの診断は関係自身の診断として扱わず、名前・件数を付けて分離した。表示省略はunknownや関係不存在と区別する。

## 固定課題と実入力

`preplan.md`とSHAを変更前に固定した。大きい入力はVendure commit `aba3e9c45baf056bb7656532a2511b3f42ae35b5` の852 sources、3,924 nodes／13,060 relations、5,774 diagnosticsを持つ部分解析graph。小規模実repoは35 sources、164 nodes／385 relations。graphやsource、既存fixture/oracleは不変。

- OrderService page5/6: 24 nodes／48表示relations、表示前94 relations。描画される OrderService→ListQueryBuilder の `imports` はresolver evidence `order.service.ts:171`。
- 同page外の OrderService→ConfigService `injects` はnestjs evidence `order.service.ts:160`。図のnode/edgeを暗黙追加せず、同じpageから選択・source・Returnを行う。
- overviewの AdminApiModule→DataImportModule は `depends_on` と `imports` が別ID。`api/api-internal-modules.ts:214` のnestjs/resolverを区別する。
- 小規模実repoの ArticleController→ArticleService `injects` は `src/article/article.controller.ts:20`。token要求であり、宣言24/handler25・import3、実行callや実装解決に置き換えない。このrelationもcontrollerの初回pageには非描画。
- Vendureの GraphqlValueTransformer.deepMergeChildren 自己`calls`は `api/common/graphql-value-transformer.ts:227`。ApiKeyTranslation→ApiKey `imports`は `entity/api-key/api-key-translation.entity.ts:13`、逆向きは `entity/api-key/api-key.entity.ts:91`。TypeORMのDB関係には拡張しない。

## 操作と応答の検証

1440×900と390×844。Apple M4／32GiB／Darwin27.0.0、Node24.22.1、pnpm11.8.0、Playwright Chromium153.0.8010.12。主要なtoken関係について入力×幅ごとに3試行、計12試行・48操作。pointerとkeyboardで同じcanonical IDを選び、根拠→実loopback source→同じ関係のsummaryへのReturnを確認した。操作直前から期待する表示/focus＋2 RAFまででautomation overheadを含む。phase3の全36試行は反復していない。

| 入力 / 幅 | 選択 中央値 / 最大ms | 根拠表示 中央値 / 最大ms | source 中央値 / 最大ms | Return 中央値 / 最大ms |
| --- | ---: | ---: | ---: | ---: |
| Vendure / 1440 | 120.9 / 136.8 | 83.4 / 87.3 | 158.9 / 159.8 | 60.6 / 60.7 |
| Vendure / 390 | 106.4 / 119.4 | 70.1 / 87.3 | 221.6 / 222.4 | 66.4 / 68.4 |
| small real / 1440 | 75.3 / 75.9 | 53.1 / 53.7 | 94.5 / 94.9 | 58.3 / 58.3 |
| small real / 390 | 75.9 / 76.4 | 51.9 / 52.5 | 94.3 / 95.0 | 58.7 / 59.5 |

主要48操作は全て、事前の中央値500ms／最大1,000ms（source最大2,000ms）以内。初回・遅い値を除外していない。summaryのfontは13.6px、主要buttonは44px、横overflow0。大きい入力は24/48、小さい入力の対象pageは24/34を維持した。source Returnは同じrelation、scope/page、camera、遮蔽されないsummary focusを確認。reimportで古い関係・sourceは復活しない。既存Flow viewの状態保存とshared membershipも関連テストで維持した。

描画中のimportsは既存directed text alternativeからpointerで選び、SVGのkeyboard選択でも同じIDを確認した。全48本の重なった線について、pointer位置だけで常に一意に選べるという保証はしない。密な図ではこの既存一覧が明示的な選択経路になる。別kind・自己辺は両幅で確認し、逆向き2関係×2幅の4チェックは複数evidenceから指定file/lineを選んで確認した。

実IABでも通常幅・390pxで選択、根拠、source160/171/20、Returnを操作した。選択中の一件だけのcaptionとsummaryを読み、非描画relationとunknown/省略を区別した。390pxの図全体は縮小され、全nodeや線を図だけで読む制限は残る。関係の説明・根拠はSVG倍率に依存しない文字で読む方式とした。

## 失敗記録と独立評価

新しい関係選択/Returnの回帰E2Eは修正前に両幅FAIL、修正後に両幅PASS。独立レビューで追加テストの空Setの型推論エラーを検出し、Set<string>を明示してcanonical型検査を再実行した。失敗ログもtypecheck-before-fix.logへ保存した。測定driverの初回にはclass名の綴りとArticle relationの描画有無の仮定を訂正した。次のrunの主要12試行は完了したが、補助の逆向きimportsに4つのevidenceがあり、driverの非一意locatorで両幅が停止した。元raw/logは残し、その2関係×2幅だけをfile/line指定で再確認した。予算や製品の動作を緩めて成功扱いにしていない。`raw-after.json`には補助driverの失敗も残っており、全run無失敗とは主張しない。

独立Sol medium reviewer1名が、before実IAB画像だけで回答を固定した。その時点では通常幅の3関係と根拠は読めたが、390pxの一部画像には選択関係/Detailsが映らず不明とした。afterの同じ設問では両幅で171/resolver、160/nestjs、20/nestjsを関係タイトルに結び付けて読み、非描画と不存在、unknownと省略、token要求とruntime実装を区別した。before/after回答は上書きしていない。続くsource照合で回答と根拠の一致を確認し、型エラー修正後の最終レビューに未解消P1/P2指摘はない。結果はreviewer記録に保存した。これはAgentの技術的な画面読解であり、人間初見の理解速度・認知負荷・製品価値の評価ではない。

## 検証・保全・証拠

- `pnpm web:typecheck` 成功、`pnpm web:test` 255成功。共有description、別kind/逆向き/自己辺の根拠対応、既存契約を含む。
- `pnpm web:build` 成功。生成Static Assets検査を含む。
- `CBC_E2E_GRAPH_PATH=<既存fixture graph> pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts navigation.e2e.ts flow-view.e2e.ts source-inspection.e2e.ts`: 初回18成功・1失敗。追加した案内文が既存の部分一致selectorにも一致したため、既存summaryを完全一致で指定し、その1件の再実行が成功。計19関連ケースを確認した。
- `pnpm audit --json`: exit0、全severity0。phase3検索修正と既存Undici限定override/lockfileを維持。
- 全Rust／完全CI／hosted CIは実行していない。CompanionはdisabledのためNOT_RUNで、設定を変更していない。

証拠root: `$CODEX_HOME/validation-evidence/codebasecanvas/issue-56/run-20261025-phase4`。

`start-binding.json`と`before/`は開始時36ファイルのhash一致・コピーと、前段の不変copy/HEADから照合した関連9ファイルを記録する。`phase4-code.patch`はそのbaselineとの差分だけ。`preplan.md`、`harness-notes.md`、`before-observations.json`、`raw-after.json`、`summary.json`、`reverse-results.json`に課題・生値・失敗・訂正・結果を残した。`screens-before/`と`screens-after/`は前後の実画面。`reviewer/`に固定回答、source照合、今回最終レビューを保存する。`final-artifact-binding.json`でsource/graph、今回差分、旧成果、画面、配信assetのbytes/SHAを結び付ける。最終照合では45 baseline中37ファイルが不変で、変更は今回8コード/テストファイルと新規の本記録に限定された。旧証拠・固定入力1092件はhash不一致0、原checkoutは既定HEADのままclean。配信JS/CSSとlocal buildのbytes/SHAも一致した。helper起動は同じ明示rootとbuild assetsを使用し、private session URLは共有資料へ含めない。

本記録は#56 phase4のローカル成果。人間評価0/NOT_RUN、#30 NOT_EVALUATED。#56全体完了、大規模一般保証、release GO、production動作を主張しない。Cursorの実アプリ位置確認・設定/login修復、commit/push/PR/merge/release/deploy/Issue更新は実施していない。
