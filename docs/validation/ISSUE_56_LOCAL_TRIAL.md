# Issue #56 — Goal v6 ローカル試用

2026-10-26 JST。v5の未コミット成果を保全した専用checkoutで行った、Agentによる技術的試用リハーサル。Goal v6は作業名であり、製品v0.6、正式PoC完成、公開版への統合ではない。

## 成果と入口

[ローカル試用の入口](../LOCAL_TRIAL.md)に初回準備、対象root、CLI解析、graph選択、任意source許可、探索、コピー、終了・再開、再解析を集約した。README、MVP_SCOPE、CANVASと画面内の案内を現在の実装に揃えた。新launcher、daemon、watch、schema、解析能力、認可方式は追加していない。

実際のcheckout・入力・起動中process・再開commandは、今回のローカル証拠directoryの`START_HERE.md`を入口とする。session URL/tokenとabsolute source rootはこの公開可能な報告やgraph/Contextに掲載しない。

## 観測前に固定した課題と結果

正答は`tasks.json`に実画面操作前に固定し、従来oracleと固定sourceを利用した。対象repoの依存install、script、アプリ、DBは起動していない。

| フロー | 固定対象と結果 |
| --- | --- |
| 全体像→HTTP endpoint→source→戻る | 小規模実repoでSystem overview→ArticleModule→ArticleController→GET /articles/:slugを辿った。handlerはfindOne、sourceはarticle.controller.ts:38–40。1440×900と390×844の実IABでpointer/keyboard操作、source一致と戻り先を確認。 |
| 密図・ページ外・48件上限外の関係 | Vendure部分解析graph（3,924nodes / 13,060relations）のOrderService scope page 5を使用。24nodes / 48relationsの通常図から、ConfigService（source:160）とHistoryService（source:173）の要求tokenを選択し、両端と向きを一時図で読んだ。両画面幅でsource一致・元cameraへの復帰・横overflowなしを確認。同じ両端のAdminApiModule→DataImportModuleについてdepends_on / importsを別kindのまま照合。 |
| unknown→次に読むsource→Context貼付け | fixtureのUsersService.choose(instance)でcomputed targetのunknown（users.service.ts:12）を表示省略と区別して読んだ。static/instanceのfindを混同しない。ノードContextとAuthService→TokenRepositoryの要求token関係Contextを両画面幅で実clipboardへコピーし、別のローカルtextareaへ⌘Vで貼付けた。4組すべてbyte一致。 |

全体密図の全ラベル・全関係が一度に読めるとは判定していない。boundedなscope・検索・Details・選択関係の一時図を組み合わせて利用する。`injects`は要求token、対応した`calls`は静的callであり、実装解決やruntimeの実行を意味しない。unknown、表示省略、Context上限の区別を維持した。

## 終了・再開・再解析

使い捨て小規模source copyだけで、事前固定の`@Get(':slug')`→`@Get('trial/:slug')`を38行目に適用した。旧graphから現在sourceを開いてもsnapshot一致はunverifiedと表示された。CLI再解析と同名graphの明示再選択後、新endpointが現れ、旧選択・関係図・preview・コピー成功表示は消え、source許可もresetされた。

自分のhelperへSIGINTを送り、停止後の許可失敗と読み込み済みCanvasの保持を確認。同じportで再起動し、新session URLを新tabで開き、graphの再選択・rootの明示再許可が成立した。Web単体のpreviewではhelper非接続を説明し、図とContextを利用できた。assets不在、port占有、root不在、graph未生成の4ケースはexit 1で、代替root/port/fileへ切り替わらなかった。

## 失敗と修正

- 同portの新session URLを古いtabへ貼るとfragmentだけが変わり、旧sessionのrequestが拒否された。認可コードを変更せず、旧tabを閉じ新tabで開く通常手順をguide/UIへ明記した。`request_rejected`にも次操作を表示し、同port再開のE2Eを追加した。
- 新E2Eの初回2件はテスト側clipboard権限不足で失敗した。既存のgrantPermissions方式に揃えて成功。新tab再開の追加時には閉じたpageのpreview locatorが残るテスト不備でも2件失敗し、page差替えと同時にlocatorを更新して成功した。各失敗log/traceを保存した。
- 貼付けtabが選択中のviewport変更で、名目1440の3試行が実390になった。`invalid-viewport-trials.json`へ隔離し、合格から除外。実DOM寸法・画像寸法を確認して1440の3件を取り直した。
- Web修正のbuild中に稼働previewの旧assets参照が残り、静的画面の検証が一度中断した。自分のpreviewを停止→build→再起動し、現行assetsで確認した。Web自体の再build前は配信を停止する手順を追記。対象sourceの再解析にはWeb再buildは不要。

## 検証と独立評価

| 実行command / 操作 | 結果 |
| --- | --- |
| `pnpm install --frozen-lockfile --ignore-scripts` | 新しい専用checkoutで成功。109 packages。 |
| `cargo build --workspace --locked` | 成功。v6固有のrepo外target領域を使用。旧cacheへの共有書込なし。 |
| `pnpm web:build` / `pnpm web:preview --port 5310` | 成功。静的assets検査と生成設定の境界テスト1件を含むbuild、実起動、終了・再開を確認。 |
| `pnpm web:typecheck` | 成功（srcとe2e）。 |
| `cargo test --locked -p codebasecanvas-analyzer --bin local-source` | 10 passed、0 failed。 |
| `CBC_E2E_GRAPH_PATH="<fixture-copy>/.codebasecanvas/graph.json" pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts local-trial.e2e.ts source-inspection.e2e.ts relation-context.e2e.ts` | 最終18 passed（21.4秒）、0 failed。新しい再開・再解析2件を含む。 |
| `pnpm audit --json` | 成功、全severity 0。 |
| `git diff --check` | 成功。 |
| 実IABの3フロー、source・Context照合、⌘V | 上記の両画面幅で成立。headless E2Eと区別して保存。 |

独立reviewer 1名（Sol medium）が、まず画面だけの関係・unknown・次操作の回答を`reviewer-stage1.md`へ固定し、その後graph/source/Context/今回差分/起動・permission説明を照合した。修正範囲の最終レビューとflow3の取り直し・貼付け照合を完了。今回範囲の未解消P1/P2は0。Agentによる評価であり、初見ユーザーの価値評価・正答率ではない。

今回は製品コードの案内文、error表示文、文書、E2Eと生成物ignoreの限定変更で、helper/CLI/認可処理/build/CI設定は変更していない。完全`ci`、Rust全test、Web全unit、無関係なE2E matrixは再実行していない。過去の成功件数を今回の成功証拠として転用しない。Companionの現在設定はdisabledでNOT_RUN。設定変更やAgentレビューによる代替成功扱いはしていない。

## 保全・納品と残る制約

v5の190 sourceファイル、原入力923ファイルのbytes/SHA-256が一致し、元checkoutとv5のstatusは不変。今回差分は`baseline-files.json`との比較で区別する。生成cache、node_modules、dist、入力、秘密URLはsource成果に含めない。最終配信HTML/JS/CSSはlocalファイルとbytes/SHA-256で一致。graph/Context等22出力でhelper tokenとabsolute local rootの混入0を確認した。

検証専用のsmall/large helper、静的preview、clipboard貼付けserverは本人性を照合して終了。ユーザー向けにはfixture copyを選んだhelper画面を一つ残し、source許可は未許可。`START_HERE.md`に作業場所、入力、現在processの停止と再開、一般guideを記載した。

今回整理した文書差異は、READMEの古い機能・配信準備・依存版、MVP_SCOPEのCytoscape中心記述、CANVASのContext境界とsource/IDE非対応の表現、一般的なserver APIなしと任意loopback helperの区別。提示された初期AGENTSのCLI/E2E未実装記載も現況と異なるため、現在checkoutのAGENTSと実装を優先した。歴史的記録やGitHub Issueは変更していない。

人間評価は0 / NOT_RUN、#30はNOT_EVALUATED。Cursor経路を変更しておらず、今回の実Cursor起動・既定profile修復はNOT_RUN。source snapshot一致のhash保証、自動同期、runtime、多言語、未対応解析の拡張はない。commit/push/PR/merge/release/deploy/Issue更新は未実施。納品は未コミットのローカル試用版とmanifest/hash・再現手順である。
