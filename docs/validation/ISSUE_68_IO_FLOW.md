# #68 I/O Flow View — local implementation / Agent evaluation

対象は #68 の実装・Agent engineering 評価フェーズ。v0.1 wire schema、Analyzer の解析能力、#30 の判断、#56 の source server は変更しない。人間評価は **NOT_RUN / 0名**、#30 Decision は **NOT_EVALUATED** のまま。

## 入力と比較条件

- 製品 baseline: main `7107a6ae7a423b7a2b85b4c0b087143a73abb42f`。旧評価キットの製品 `b48df42…` とは別。
- 実repo: `lujakob/nestjs-realworld-example-app` / `c1c2cc4e448b279ff083272df1ac50d20c3304fa`。その source / root config を既存 frozen manifest と再照合。対象アプリ・依存install・DBは起動しない。
- Fixture: 現行 CLI による fresh graph と既存の手定義 oracle。oracle/source は変更しない。
- 4比較課題: fixture `POST /auth/login`、`GET /users` の **line 10 / alias**、実repo `GET /articles`、`GET /profiles/:username`。入口、Controller/handler、所属、確認可能な関係、共有、不明区間、次に読む file:line を回答する。
- 同じ graph / 1440×1000 viewport。変更前の実画面を保存し、独立 reviewer が画像のみの回答を固定した後に source oracle を固定。純粋投影の最小テスト・初期コード作業と oracle 確定は並行し、Flow UI 実装・評価より前に正解を固定した。正解を投影結果へ合わせていない。比較は回答の正確さ・欠測・誤認・到達操作の確認であり、厳密な事前登録実験ではない。
- reviewer は指定 `gpt-5.6-sol` medium、主実装者とは別の1 Agent。図とソースの複雑な照合および TypeScript review を集約。変更後の同 reviewer は学習済みで、速度改善・初見UX・人間価値を実証したとはしない。

## 実装

`flowView.ts` は validated immutable SystemGraph の index と bounded projection。初期は入口・Controller・宣言 handler・これらの requested tokens / supported same-class targets・正規 membership。選択 node は独立に表示へ含める。明示した origin の incoming / outgoing 1-hop だけ展開し、全graphの追加走査で欠落を補わない。上限24 nodes / 48 canonical relations。省略総数と各 node の省略 incident relation 数を表示する。

Module contains に基づく lane、複数所属の単一 shared card、所属が記録されていない lane を使う。Endpoint/method は検証済み lexical owner の所属を継承する。domain、role、provider 実装、call、DB を名前から推定しない。typed arrow row は独立した canonical relation であり連続した実行経路ではない。

局所 node diagnostic、graph の call scope、単なる表示省略を別表示する。未知の node/edge を追加せず、zero diagnostic / no edge を不存在としない。既存検索・navigation・Details・source位置・evidence・Copy Context を使い、view切替で選択と展開を維持、再importでresetする。cardのDetails操作で共有panelへ移動でき、Returnで選択cardへ戻れる。static/instanceは操作名でも区別する。

## 証拠と再実行

repo外の永続証拠 root:
`$CODEX_HOME/validation-evidence/codebasecanvas/issue-68/run-20261024/`

- `before-*.png`, `after-initial-*.png`, `after-final-*.png`: 同一graph/viewportの実画面。
- `review-baseline-blind.md`, `review-source-oracle.md`, `review-flow-initial-blind.md`: 画像回答→source正解→変更後画像回答を別々に固定。
- `fresh-source-audit.json`: source/config hash、canonical validator、既存 source-first 台帳との fresh照合。
- `real-journey*.log`, `real-journey.json`: 実repo全体のimport、初期/密な局所/明示展開、Details unknown、実Clipboard、view切替、再import。通信・page errorを記録。
- `red.log`: 実装前の投影test未解決による失敗。`state-regression-red.log`, `flow-e2e-red.log`: same-entry再選択で展開が消える回帰の修正前失敗。same-entry no-opで修正。
- 初期 typecheck はcaseだけ異なるmodule名解決とtest変数の型で失敗。`FlowDiagram.tsx`への命名と型注釈で修正。初期E2E harnessの環境変数不足・検索locator複数一致・Markdown escape/Context本文省略への誤ったassertionもログに保持。これらを製品のunknown欠落とは扱わない。

ルートからの対象検証:

```sh
pnpm web:test
pnpm web:typecheck
pnpm web:build
pnpm web:e2e
```

`web:e2e` は現行 Rust binary build → 使い捨てfixtureへCLI → 現行Web build → 実File入力の既存Chromium suite。実repo journeyは証拠rootの `real-journey.cjs`、viewportと測定方法は出力JSONを参照。実repoは164 nodes / 385 edges / 116 diagnostics。初期Flowは5 nodes / 9 relations、ArticleController展開は24 / 37で上限表示を確認。

## 評価結果・制約

初回独立レビューは **BLOCK / P1なし / P2 3件**。初期画面で4入口のhandler名を全件再構成でき、sourceと矛盾する断定や架空edgeはなかったが、以下の操作上の問題を一括修正した。

| 指摘 | 修正 | 回帰チェック |
|---|---|---|
| 狭幅・長大FlowでDetailsが約7441px下に残る | cardの明示Details/evidence controlで共有panelへfocus、Returnで選択cardへ復帰。desktop panelはsticky | 390pxでEnter→panel focus / viewport内→Returnでcard focus |
| static/instanceのfindが同名操作になる | 既存identity decoderでcard・relation・Expandにmethod kindを併記 | static/instance buttonを一意に選べる |
| Flow検索がModuleのkind展開を約束する | 共通navigation labelをview別にし「selection only」を明記 | 検索文言と表示された選択nodeを照合 |

修正後の対象E2Eは2/2 PASS。最終 **Agent engineering verdict: ALLOW / 残存P1/P2なし** (`review-final.md`)。同Agentが変更後4入口画像と自身の5操作画像を目視し、390pxでDetailsへのfocus/復帰、desktop長大Flowでsticky panel、static/instance relation端点、検索文言を再確認した。exact 24 nodes / 23 relationsが全件収まる場合の誤った上限警告も赤テストで再現し、実際の追加拒否またはedge候補48超の場合だけ警告する修正を限定再レビュー済み。

最終検証 (`final-checks.json`): Web tests **13 files / 250件**、型検査、現行CLI→fresh fixture→Web build/Static Assets検査→Chromium E2E **7件**、すべてexit0。実repoの最終build journeyもexit0、追加HTTP0 / pageerror0。最終assetは `/assets/index-C97IOWN5.js`。Rust全test/clippy、完全CI/hosted CIはUIの今回範囲では起動していない。buildの既存500kB chunk警告は残る。

Companion Stop Review Gateは **NOT_RUN**。手動 `review --wait --scope working-tree` を最終差分で1回実行し、exit1 / HTTP400: `The 'gpt-6.1-sol' model is not supported when using Codex with a ChatGPT account.`。判定なし。Stop設定もdisabled。`companion-review.log` / `.exit` / `companion-status-final.txt` に保存し、設定やモデルは変更しない。独立AgentのALLOWをCompanionのALLOWに読み替えない。

既存の解析限界は維持。Module未解決 **5/21**、DI **9/14**、Endpoint **0/21**。Module/DIは暫定20%上限を超え **EXCEEDED**。callsは141 examined / 7 emitted / 134 skipped。Graphのない区間をUIの線で補っていない。実repoの現行Graphではhandlerの注入先callを描けず、TypeORMのrepositoryやrequest→DBを保証しない。

実repo ArticleService のCopy Contextはサイズ上限によりdiagnostic本文27件を省略したが、局所diagnostic27・skipped62・省略27とscopeを保持。Detailsでは個別本文に到達できる。これはFlowの解析成功ではない。

測定は単一ローカルPlaywright操作の単調時計（DOMの観測可能なreadyまで）、automation overhead込み。統計・他環境・大規模repo・初見速度・screen reader・runtime正確性は未評価。commit/push/PR/merge/deploy/Issue更新は実施しない。

## ローカル利用

作業場所: `$CODEX_HOME/worktrees/issue-68-io-flow/codebasecanvas`。元checkoutの `cd04fc78…` / cleanを維持。現在の最終build previewは `http://127.0.0.1:5199/`。

再起動は上記作業場所で `pnpm --filter @codebasecanvas/web exec vite preview --host 127.0.0.1 --port 5199 --strictPort`。変更を加える場合は同場所で `pnpm web:dev`（既定 `http://127.0.0.1:5173/`）。

File inputで次のいずれかを選び、検索またはHTTP entryで入口を指定して I/O Flow View を選ぶ。

- 実repo: `$CODEX_HOME/validation-evidence/codebasecanvas/issue-68/run-20261024/input/.codebasecanvas/graph.json`
- fixture: `$CODEX_HOME/validation-evidence/codebasecanvas/issue-68/run-20261024/fixture/.codebasecanvas/graph.json`

最終実repoでimport 130.84ms / Flow切替49.80ms / dense展開34.83ms（24 nodes / 37 relations）を単発観測。比較条件・限界は前述のとおり。`EVIDENCE_INDEX.md` / `identifiers.json` / `SHA256SUMS.txt` に前後画像・source照合・差分とhashを集約した。ユーザーは自分で入口・展開・根拠を操作できるが、#68全体の人間価値評価や#30 release判断の完了ではない。

## 2026-10-25 親評価者による受入修正

親の実画面評価で「カードgrid＋関係一覧では図として線を追えない」「24 nodesでFlowが約9989.53px」のP2を確認し、connected native SVGと固定viewportへ変更した。Module所属・canonical端点・矢印・requested tokenとunknownの区別は維持。edge evidenceは共通Detailsへ表示し、長い説明は明示開閉へ移した。darkのノード文字色回帰も明示foreground/backgroundで修正。

2巡目は、長い線が無関係なnodeを横切るP2を共有ルーティングの設計として解消。個別座標patchを重ねず、行の上の空白帯と列間の空白通路を全laneで共通利用する。実SVGを2単位ずつsampleして真の両端以外のnode内側矩形と比較する観測チェックで、実repo37本中26本の交差を修正前に検出し、修正後は0。共有laneも親が11/15本の交差0と単一UsersService・2所属を独立確認した。

別原因のkeyboard focus矩形はgroup outlineを外し、実線の青色強調とラベル下線に統一。focus/Enter選択は維持。親が最終asset `index-CDL6RAIb.js` / `index-4fxzLfCx.css` を実画面で確認し、今回の限定した静的図面評価を **受入、残存P2なし** とした。前回ALLOWの転用ではない。

新証拠はrepo外の `issue-68/connected-20261025/IMPLEMENTATION.md` と `issue-68/routing-20261025/ROUTING.md`。親の根拠は `issue-68/evaluator-20261025/` のreview-round1/round2、final-focus-proof.json、final-dense-selected.jpg等。旧runの画像・記録は上書きしていない。

最終build previewは **http://127.0.0.1:5200/**。現行sourceとhash一致する別copyのbuildで、served HTML/JS/CSSのbytesも照合。1280×720でFlow799.98px / SVG419.59px / document2515px、24 nodes/37 edges。初期Articles/Profilesの5 nodeは同じdiagram viewport内で読め、選択線の両端fit、Details/unknown/Copy Context、390px keyboard Details/Returnを実操作した。

関連検証: Web252件・型検査・build成功。connected段階で既存分を含むE2E8件成功、その後のrouting/focus差分は対象Flow E2E3件成功（描画線の交差、共有、canonical方向、light/dark、keyboard focus/Return、根拠、Context、切替、再import）。最終のfocus CSS後に無関係な完全CIや新規探索レビューは起動しない。Companion Gateは無効のためNOT_RUNを維持。人間評価NOT_RUN・#30 Decision NOT_EVALUATED、解析限界、未commitのローカル納品という境界は変えない。
