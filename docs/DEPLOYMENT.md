# Static Assets 配信手順（Issue #28）

旧版の配信は [#28 の公開記録](https://github.com/albert-einshutoin/CodebaseCanvas/issues/28#issuecomment-5846306720) を参照してください。[公開Web](https://codebasecanvas.einstein-4s-1110.workers.dev/) は #56 のSVG版に更新済みです。以下の配信操作には別途明示的な許可が必要です。

## 固定環境と成果物

Node 24.2.0 以上の24.x、pnpm 11.8.0、Rust 1.96.0を使います。Webの固定バージョンは [apps/web/package.json](../apps/web/package.json) と lockfile に従います。

以下はrepository rootから実行します。

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm web:build
pnpm web:preview
pnpm web:deploy:check
```

`web:build` はVite build後に生成設定と公開assetを検査します。入力は `apps/web/wrangler.jsonc`、生成設定は `apps/web/dist/wrangler.json` です。今回確認した生成設定の `assets.directory` は生成設定からの `.` で、`apps/web/dist/` の `index.html`、`assets/` 内のJS/CSS、`_headers`を指します。生成 `.assetsignore` は `wrangler.json` と `.dev.vars` を公開assetから除外します。入力設定には `assets.directory` を重ねません。アプリ用Workerの `main`、API、storage/service/secret binding、route、custom domainはありません。`codebasecanvas` は既存の配信先です。`compatibility_date` は `2026-09-24`、Wranglerのツールtelemetryは `send_metrics: false` です。

`web:preview` は新しいbuild後、`http://127.0.0.1:4173/` のloopbackだけでCloudflare Vite pluginのpreviewを起動します。strict portで、既存serverがあれば失敗します。`web:deploy:check` はbuildと検査の後、`apps/web`をcwdとして `wrangler deploy --config dist/wrangler.json --dry-run --outdir .wrangler/dry-run` を実行します。dry-runの一時出力はclient assets外でgit管理対象外です。`--dry-run` は実deployや認証・公開URLの成功を意味しません。これらのコマンドはGraphや解析対象sourceを引数やupload対象に渡しません。

## 公開工程

実deployの許可を得た後にのみ、対象accountと既存WorkerをCloudflare Dashboardで確認します。`pnpm --filter @codebasecanvas/web exec wrangler whoami` で認証先を確認し、必要な場合だけWranglerのログインまたは権限を限定したAPI tokenを準備します。環境変数を使う場合の名前は `CLOUDFLARE_ACCOUNT_ID` と `CLOUDFLARE_API_TOKEN` です。値をrepository、Wrangler設定、`VITE_*` に記録しません。既存の `codebasecanvas` Workerがある場合は、上書き対象と設定を確認するまで実deployしません。

deploy直前にcheckoutのcommit (`git rev-parse HEAD`) と変更状態 (`git status --porcelain=v1`) を記録し、cleanな対象commitで `pnpm web:build` と検査を完了します。生成 `index.html`、JS/CSS、`dist/wrangler.json` のhashとasset一覧を記録し、同じbuildを使用します。**実deploy用のコマンド**は `apps/web` をcwdとして次のとおりです。

```sh
cd apps/web
pnpm exec wrangler deploy --config dist/wrangler.json
```

実行後は実URL、deployment/version ID、対象commit、生成設定とasset hashを同じ記録へ残します。URLやaccount名を推測で埋めません。公開先ではHTTPSの `/` と `/review` の直接navigation/reload、JS/CSS、security headers、ローカルGraphのFile選択・Canvas・Copy Contextを確認します。DevToolsまたはPlaywrightでGraph読込前から通信を監視し、Graph内容を送信するリクエストがないことと、Cloudflare側にWorker API・禁止bindingがないことを確認します。

Cloudflareが配るのは製品のHTML/JS/CSS等です。利用者の `graph.json` はFile APIでブラウザ内に読み込み、アプリにはGraph upload/API/storageを追加していません。静的ページとassetの通常requestは発生します。ローカルChromium E2Eの非送信観測は、その期間・環境に限る証拠であり、公開先の確認を代替しません。


## #56 の初回配信記録（2026-12-27 UTC）

[対象コミット e7d8beb](https://github.com/albert-einshutoin/CodebaseCanvas/commit/e7d8beb220a21aeb34a17faf59cd5d63373c1be9) を既存Workerに配信した。deployment `9a12bbb3-3e66-46d3-8770-d774228be4ae`、version `59e758bf-9d3f-49d6-9407-b77064fa8f48` に100%割り当て。bindingは0件。Chromiumで `/` と `/review` の直接表示と再読込を確認し、全12応答の内容とヘッダーを照合した。サンプルとローカルの使い捨てgraphを開いてContextをコピーし、操作中の追加リクエスト、遮断、ページエラーは各0件だった。以下は初回の `dist/` 内のSHA-256。後続版は更新ごとに別記録を作成する。

```text
4f83140d5f4293ab55bd1207327e995c83258f1e7d3145b1b5d7a3d17fdfe0a7  .assetsignore
9be2ed1bf296901dc8675d89b311f2dd7d213db48cfc122199f8bf28a4730f9c  _headers
95315bb21e4a6b028425ccb5ba142a3d00bf7de1e4c49b54c12486b489f0bb35  index.html
010f135fde83e3f87257220766e834baa647903a5aa680ba803f2501089073bd  assets/index-C9d4bLm3.css
5ea4cfdd85715b08a2b9468efa8b0f5c701f4f7d73e8da79a7647c745f05e7f1  assets/index-CCRaDBx6.js
ceeb81c34443d74c649aa0d50fa35c1423aba1e3ab2bdac0e2294b8b0eda7452  wrangler.json
```
