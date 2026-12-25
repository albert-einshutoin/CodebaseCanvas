# Issue #56 source inspection / Cursor (v4)

## 起動・許可・停止

Unix環境と既存Rust/Node/pnpm toolchainを使う。クラウド接続・依存追加なし。

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm web:build
cargo run --locked -p codebasecanvas-analyzer --bin local-source -- --root '/absolute/local/repository' --assets apps/web/dist --port 5204
```

rootはCLIだけで指定する。表示されたsession URLをブラウザで開く。fragmentのsecretはブラウザmemoryへ移しURLから除去する。secretは公開/画面記録に含めない。graphをimport後、Local source / Cursorを開き、Allow selected local repositoryを明示操作する。root名を確認し、宣言またはevidenceのPreview sourceを選ぶ。rootを変更する場合はhelperをCtrl-Cで停止し、新しいroot/portで再起動する。

Canvas/Copy Contextは通常の静的previewでも使える。source/IDEはhelperの同originだけ。未許可・取消・期限切れではsourceを取得しない。Revokeは成功応答後に取消済みと表示し、応答失敗では未確認と表示する。graph再import、ページを離れる操作でも取消要求を送り、tab crashや到達不能時は30秒leaseで失効する。同時に許可できるtabはhelperあたり1つ。別tabの使用中は明示エラーとなる。helper停止ですべての権限とcacheを破棄する。再読込時は元のsession URLを開き直し明示許可する。

## 操作と境界

- 既存の全体→Module→Component→Endpoint/Method/関係のdetailsから、宣言または選んだevidenceの記録file/lineへ進む。証拠位置を別の構文へ推測変換しない。
- 最大1MiBの通常UTF-8 fileだけを読み、応答は120行/64KiBまで。範囲のハイライト、context、切り詰めを表示する。line不在はpreviewなし/file-only Cursor。endLine不在は開始行の周辺context。
- graphにsource hashがないため、snapshot/current source一致は常に未検証。時刻や同名から一致としない。再読時のbyte変更とpreview後の変更を検出する。
- missing/行不在/oversize/encoding/symlink/root変更は明示失敗。外部fileや別行へfallbackしない。dot/hidden path、依存・生成directory、非source拡張子も拒否する。
- Cursorは固定native executable + app内cli.jsをshellなしの引数配列で実行する。起動commandの非0/タイムアウトとapp process不在を明示失敗にする。UIのlaunch requestedはOSへの起動要求であり、実際のfile/lineはCursor側で確認する。IDE未導入でもpreviewは使える。
- 閉じるは元のsource buttonへfocusを戻す。Return to diagramは元の選択へ戻る。source dialogはCanvas selection/cameraを変更しない。selection/view/scope/reimport変更は古い取得をabortし応答を捨てる。
- source全文/absolute root/secretはSystemGraph、Copy Context、永続storageへ保存しない。

設計比較と同一ユーザーprocessの競合に関する限界は `docs/adr/0056-local-source.md`。

## 対象検証

```sh
cargo test --locked -p codebasecanvas-analyzer --bin local-source
pnpm web:typecheck
pnpm web:test
# built Web と固定fixture graphが必要。source-inspection testは使い捨てcopyだけを変更する。
CBC_E2E_GRAPH_PATH=/absolute/fixture/.codebasecanvas/graph.json pnpm --filter @codebasecanvas/web exec playwright test --config playwright.config.ts e2e/source-inspection.e2e.ts e2e/navigation.e2e.ts e2e/flow-view.e2e.ts
```

Rustは悪性path、Host/Origin/secret、request順序、未許可/取消/lease、symlink、root差替、oversize/encoding/範囲、preview後変更とliteral Cursor引数を検証する。Playwrightは390×844/1280×720往復、evidence、Copy Context非混入、遅延取消/再import、missing/line不在/encoding/oversize/file-onlyを検証する。自動E2EのIDE要求はmockし、実Cursor起動は親評価の独立証拠と区別する。

## 今回の評価状態

worktree、hash、preview、実IDE、検証ログ、親受入はローカル証拠ディレクトリの最終bindingを正本とする。初見の人間評価0/NOT_RUN、#30 NOT_EVALUATEDを維持。hosted CI、commit/push/PR/merge/release/deploy/Issue更新は今回の範囲外。

### 明示profileでの今回限定実IDE評価

既定profileは保存先障害（ENOTDIR）があり未修正。親許可で作成した空の評価directoryを `--cursor-profile /absolute/evaluation/cursor-profile` でhelper起動時に指定する。rootとprofileは分離する。macOS IPCのためcanonical profile pathは80 bytes以内（例: /private/tmp/cbc-v4-cursor-XXXXXX）とする。拡張はprofile内へ分離して無効化し、サインイン/既存設定移行をしない。引数未指定時にこのprofileへfallbackすることはない。画面はdefault/explicit isolated evaluation profileを区別する。今回のprofileを一般配布物へ含めない。

## v4最終結果（2026-10-25）

- 親評価: ACCEPT（Issue #56 phase 2）。専門最終指摘範囲: ALLOW。
- 完全ローカル `pnpm run ci`: PASS（Rust 201、Web 253、E2E 22）。Web型/build、fixture型、評価helper検証も同入口で通過。
- clean copy: frozen install/build/loopback helper起動/未許可read拒否 PASS。内蔵diskのENOSPCで初回installを止め、削除後に外部disk上の使い捨てcopyで確認し、そのcopyも削除した。
- `pnpm audit`: FAIL、24件（high 7 / moderate 13 / low 4）。pnpm lock、root/Web package manifest、Cargo lockは保護されたv3と同一。依存の追加/更新やaudit修正はしていない。audit-cleanやrelease判断には読み替えない。
- 配信asset: `index-CV3S8VOX.js` / `index-Cj9utgVU.css`。完全検証後も親受入候補と同一。
- 実Cursor: 製品ボタンから短い明示profileで起動し、親がexact file URLとLn24,Col1をnative AXで確認。新規profileのログイン案内が本文を覆うため、Cursor内コード本文の目視は未実施。既定profileのENOTDIRも未修復。
- Companion Stop Review Gate: NOT_RUN（disabled）。人間の初見評価0/NOT_RUN、#30 NOT_EVALUATED。
- ローカル未commit成果。branch作成/commit/push/PR/merge/release/deploy/Issue更新なし。固定input、元checkout、v3成果を保護。

完全なhashと証拠は、この実行の `final-artifact-binding.json` と親の `review-final.md` を参照する。今回の完了は#56 phase 2に限定する。
