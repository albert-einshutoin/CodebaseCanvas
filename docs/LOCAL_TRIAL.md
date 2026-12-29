# ローカル試用の入口

このcheckoutのCLI、Module / I/O Flow、根拠source、ノード・関係Contextを一通り使う手順です。Goal v6は作業名であり、製品v0.6や正式PoC完成を意味しません。CLIとWebは同じcommitで準備してください。通常は `0.1.1`、宣言一覧付きの `analyze --catalog` は `0.1.2` です。この版のWebは両方と従来の `0.1` を受け付けます。

## 1. 初回準備

macOS / Linux（Unix）、Node 24.2.0以上の24.x、pnpm 11.8.0、rustup、Cコンパイラが必要です。以下はすべてCodebaseCanvasのルートで実行します。対象repoの依存・script・アプリ・DBは起動しません。

```sh
pnpm install --frozen-lockfile --ignore-scripts
cargo build --workspace --locked
pnpm web:build
```

Rustは`rust-toolchain.toml`で固定しています。生成物は`target/`と`apps/web/dist/`です。buildが失敗したら、そのエラーを解消してから続けます。
Web自体を変更してbuildし直す場合は、配信中のpreview/helperを先に停止し、build後に起動し直します。対象sourceの再解析だけならWebの再buildは不要です。

## 2. 対象を明示して解析

先に対象側で `.codebasecanvas/` をGitから除外してください。CLIは対象の除外設定を変更しません。生成先と除外の状態は `git -C "$TRIAL_REPO" status --short --ignored -- .codebasecanvas/` で確認できます。

対象rootの絶対パスを自分で指定します。空白があるパスも常に引用します。初めて試す場合は使い捨てcopyを使えます。

```sh
TRIAL_REPO="/absolute/path/to/your NestJS repository"
cargo run --locked -p codebasecanvas-analyzer -- analyze "$TRIAL_REPO"
```

成功した場合だけ`$TRIAL_REPO/.codebasecanvas/graph.json`を次で選びます。fatal errorでは旧graphが残るため、それを今回の解析成功と扱わないでください。診断がある部分解析ではunknownと対応範囲を確認します。手定義`expected-graph.json`はoracleであり、解析失敗時の代替ではありません。

## 3. 画面を開く（どちらか一つ）

### 図とContextだけ使う

```sh
pnpm web:preview
```

[静的Canvas](http://127.0.0.1:4173)を開きます。起動時にWebをbuildし直します。ローカルsourceへのアクセスはありません。graphを選択すれば探索とContextコピーを使えます。

### ローカルsourceも読む（任意）

```sh
cargo run --locked -p codebasecanvas-analyzer --bin local-source -- \
  --root "$TRIAL_REPO" --assets apps/web/dist --port 5204
```

表示されたrootを確認し、同じterminalに出る`Open ...`の**session URL全体を新しいtabで**開きます。helperがWeb assetsをloopbackだけに配信するため、別のWebサーバーは不要です。URLはこの起動専用です。graph、Context、共有文書へ貼り付けないでください。起動ログ共有時もsession URLとabsolute rootを除きます。

指定portが使用中ならエラーで停止します。既存processを終了せず、別portを明示指定してください。静的previewなら`pnpm web:preview --port 4174`、helperなら`--port 5205`です。helperのassets不在では先に`pnpm web:build`を実行します。別root、port、fileへの暗黙fallbackはありません。

## 4. graphを選び、探索する

初回は **Try the NestJS sample** で手定義データを試せます。サンプルにはsource許可がありません。実データに切り替える場合は **Open / replace local graph** を開いてください。

1. **Choose graph.json**で手順2のファイルを選びます。隠しdirectoryが見えないmacOSの選択画面では⌘⇧Gでファイルの絶対パスを指定できます。ファイルがなければCLI解析を確認します。名前・時刻だけで新しい解析結果との一致を断定しません。
   **Partial analysis** はファイル形式を検証できた一方で、解析にエラーが残ったことを示します。**Snapshot analysis** → **Show diagnostics** でエラーを確認します。エラーが0件でも全依存を解決できた保証はありません。
2. helper利用時は**Local source / Cursor**を開き、選択rootを確認して**Allow selected local repository**を押します。許可前はsourceを読みません。graphとrootの内容一致を自動検証する機能はありません。
3. Module全体像から**Open**でModule→componentへ進み、breadcrumbで戻ります。検索は全snapshotが対象です。隠れた結果は対象scopeを明示して移動します。
4. endpointを選び、所属Controller・handler・source位置をDetailsで確認します。**I/O Flow View**ではHTTP entryと展開を明示選択します。`injects`は要求token、`calls`は対応範囲内の静的callです。実装解決やruntime実行を保証しません。
5. Detailsで直接関係を選び、**View this relation with both endpoints**を押すと、ページ外・48関係上限外の両端も一時図で読めます。矢印とkindを読み、**Inspect selected relation evidence**→**Preview source**へ進みます。**Return to diagram**と**Return to Module / Flow exploration**で元の選択・cameraへ戻れます。
6. **direct diagnostics** はノード自体の診断行数、**skipped call(s)** はそのメソッド・直下のメソッド・宣言されたhandlerで未解析の呼び出し箇所数です。同じ箇所が複数カードに現れるため合算しません。**omitted** は記録済みでも図にない関係です。**Focus neighbors** で全体・このページの両端間・実際の描画の3件数を比べられます。通常図は最大24nodes / 48relations、Flowもboundedです。表示されない関係はDetailsに残ります。診断のsourceを次に読み、関係がないことを依存がない証明にしません。
7. **Copy Context**は選択node、**Copy relation context**は選択relationをコピーします。成功表示の対象名を確認してローカルeditorへ貼り付けます。source本文・helper token・absolute rootは含めません。コピー拒否時は表示されるMarkdownを手動選択できます。Contextの上限と省略理由も出力に含まれます。

source previewは現在のfileを最大1 MiB、表示は最大120行 / 64 KiBで読みます。graphは過去snapshotです。新しいCLIが指紋を記録したTS/TSXは、読み込んだファイル単位でSHA-256を比較します。不一致時は行番号に注意し、再解析するまでそのプレビューのCursor起動を無効にします。旧graphやPrismaなど指紋がない場合は **unverified** と表示します。ファイルの一致はリポジトリ全体の同一性やgraphの真正性を保証しません。

## 5. 許可取消・終了・再開

**Revoke local source access**で許可を取り消します。source previewを閉じ、図とContextは引き続き使えます。helper停止・未接続時はsource許可を得られませんが、読み込み済みCanvasは保持します。

終了は自分が起動したterminalで**Ctrl+C**を押し、その画面のtabを閉じます。起動した静的previewまたはhelperだけを止めます。閉じたtabのgraphは永続保存しません。helper許可はtab sessionの間で、30秒のleaseを10秒ごとに更新します。helper停止で全許可が失われます。

再開は手順3を実行し、graphを再選択します。helper再起動時は**古いtabを閉じ、新しく出たsession URLを新しいtabで**開き、再度明示許可します。同じportのURLを古いtabへ貼るとfragmentだけが変わり、古いsessionが残る場合があるためです。ページreloadでは秘密のfragmentを保持しません。まだ起動中のhelperでもそのtabを閉じ、元のterminalのsession URLを新しいtabで開きます。履歴のtokenなしURLだけではsourceへ接続できません。別tab使用中は閉じるか30秒待ってから明示許可します。

CursorはmacOSの`/Applications/Cursor.app`が対応先です。実行file検出は起動・ログイン・指定位置への移動成功を保証しません。既定profileの問題はCursor側で確認してください。unavailableや起動失敗でもsource preview・図・Contextは使えます。隔離profileへ自動fallbackしません。本手順は既定Cursor環境を修復しません。

## 6. source変更後の更新

1. 対象sourceを変更し、手順2のCLIを再実行します。試験変更は原本を避け、copyで行ってください。
2. **Open / replace local graph**から新しいgraphを明示選択します。同じファイル名も選び直せます。
3. 新しい構造を検索・確認し、helper利用時はrootを再許可します。旧選択・一時関係図・source preview・コピー成功表示は引き継ぎません。

旧graphのまま現在sourceを読むと構造や記録行が古い場合があります。自動watch・同期・再解析はしません。現在sourceとsnapshotの不一致可能性を表示し続けます。
