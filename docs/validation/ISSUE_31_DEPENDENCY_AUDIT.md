# Issue #31: v4 Web dependency audit remediation

2026-10-25。#31のtoolchain/lockfile所有範囲だけを扱う。#56 phase 2の未commit機能を開始時snapshotで保護し、#31全体・hosted CI・releaseの完了とはしない。

## 更新前と計画

今回取得した `pnpm audit --json` はexit 1、24件（high 7 / moderate 13 / low 4）。過去ログの値を転用せず再現した。

| package / 経路 | 区分 | 開始版 → 採用版 | 根拠 |
| --- | --- | --- | --- |
| zod（直接） | browser runtime / graph import | 4.5.4 → 4.6.6 | GHSA-mrhx-c7xc-m3w5 の修正版下限 |
| vite（直接、Vitest/Cloudflareのpeer） | dev/build | 8.2.2 → 8.2.4 | 8.2系列の修正版下限 |
| vitest → @vitest/mocker | test/dev | 5.0.0 → 5.0.3 | mockerの修正版5.0.3を同版親から取得 |
| @cloudflare/vite-plugin / wrangler → miniflare → sharp | dev/build/preview | plugin 1.60.1 → 1.63.1、wrangler 4.140.0 → 4.149.0 | miniflare 5.20261006.1-alphaがsharp 0.35.5を採用する最初の親組。1.63.0以前は0.35.4を固定 |
| miniflare → undici | dev/build/preview | 7.29.0 → 7.30.1 | 下記の限定override。EventSource/SRI等の追加修正を含む |
| vite → postcss → source-map-js | dev/build | 1.2.1 → 1.2.2 | 既存のPostCSS許容範囲内でlock解決を更新 |

Node 24.x/pnpm 11.8.0/Rust 1.96.0と検証入口は維持する。Vite 8.2.4はNode ^20.19または>=22.12、Vitest 5.0.3は^22.12/^24、Undici 7.30.1は>=20.18.1。採用pluginはVite ^8とWrangler ^4.149.0を許容する。公式registry metadataを証拠に保存した。

## 限定override

`miniflare@5.20261006.1-alpha>undici: 7.30.1` のみをrootのpnpm-workspace.yamlに指定する。上流が7.29.1をexact固定しているため通常のlock再解決では7.30.1にならない。調査時点の最新plugin 1.65.0/miniflare 5.20261019.2-betaも同じ7.29.1固定で、無関係な最新版への更新では解消しない。

対象はplugin/wranglerから同一Miniflareへ届く3経路だけ。Undiciの同じ7系列でNode要件を満たし、build・preview・既存テストで互換性を確認する。上流Miniflareが7.30.1以上の修正版を通常解決し、対応する親組へ更新できた時点でこのoverrideを削除する。監査ignore、依存除外、threshold変更、test skipは使用しない。

## 検証順序と保護

1. 開始時31ファイルのhash、未commit patch、変更候補manifest/lockを別の#31証拠directoryへ保存。
2. manifest/lock更新、strict peer install、全severity audit 0件、Web typecheck/unit/build、既存E2Eでgraph拒否/Copy Context/Flow/drill/source取消・変更検出を確認。
3. Sol mediumの専門レビュー1件で採用版・lock解決・security・互換性を確認し、指摘範囲を最終レビュー。
4. 完全ローカル `pnpm run ci` とfrozen clean copy install/build/loopback起動。内蔵diskに依存せず、clean copyは空きのある外部diskの明示的な使い捨てdirectoryを使い、終了後削除する。
5. 固定実repo/fixtureの図→宣言/evidenceソース→図を1280×720と390×844で実ブラウザ確認。過去のCursor到達を今回の再実証としない。

source権限境界、graph schema、解析範囲、UI機能、CI構成は変更しない。過去の証拠、原本input/oracle、元checkout、v2/v3成果は変更しない。人間評価0/NOT_RUN、#30 NOT_EVALUATED、無効なCompanionはNOT_RUN。commit/push/PR/merge/deploy/Issue更新なし。

## 公式根拠

- [Zod advisory](https://github.com/advisories/GHSA-mrhx-c7xc-m3w5)
- [Vite 8.2修正対象の例](https://github.com/advisories/GHSA-rq7h-c2jc-7f22)
- [Vitest mocker advisory](https://github.com/advisories/GHSA-qxg6-89mg-rqv8)
- [sharp advisory](https://github.com/advisories/GHSA-wq5f-xc86-pv6w)
- [Undici 7.30.1 release](https://github.com/nodejs/undici/releases/tag/v7.30.1)
- [source-map-js advisory](https://github.com/advisories/GHSA-68fv-2mgg-jv7q)
- [Cloudflare plugin 1.63.1 release](https://github.com/cloudflare/workers-sdk/releases/tag/%40cloudflare%2Fvite-plugin%401.63.1)
- [pnpmの親packageに限定するoverride構文](https://pnpm.io/10.x/settings#overrides)（採用pnpm 11.8.0で実解決も検証）

## 対象検証

上表の予定版を採用した。変更はWeb manifest、pnpm-workspace.yaml、pnpm-lock.yaml、本書だけ。最初のinstall後はsource-map-js 1件だけ残ったため、既存の許容範囲内でそのpackageだけを再解決した。`pnpm --config.strict-peer-dependencies=true --filter @codebasecanvas/web update source-map-js --depth Infinity --ignore-scripts` を使用し、直接依存には追加していない。

- `pnpm install --frozen-lockfile --ignore-scripts --strict-peer-dependencies`: PASS、peer未解決なし。
- `pnpm audit --json`: exit 0、advisory 0、全severity 0。
- `pnpm web:typecheck` / `pnpm web:test`: PASS（253件）。
- `pnpm web:build`: PASS、generated config/static assets検査も通過。
- 固定fixture graphで既存Playwright 22件: PASS。fixture/graph/oracleは未変更。

専門レビューは限定ALLOW（P1/P2なし）。実UIはIABで8ケースを確認し、通常幅/390pxの実repoとfixture、宣言24行・関係evidence20行、static8/instance9行、GET /usersのalias10/list7行と図への復帰を維持。コンソールerror/warn 0。390pxのstatic Return後はinstanceがcamera外にあるため、instanceへは明示検索で移動した。これは全ノードを一括表示する変更を行わない既存のbounded navigationによる。実Cursorは今回起動していない。完全ローカル検証とclean copyは次段で記録する。

## 最終ローカル結果

- 最終 `pnpm audit --json`: exit 0、24 advisoryを解消、info/low/moderate/high/criticalすべて0。
- `pnpm run ci`: PASS（Rust 201、Web 253、E2E 22）。型検査、fixture型検査、評価helper、generated static assets検査も同入口で通過。
- 外部diskのclean copy: strict peer frozen install / build / Vite preview / read-only source helperのloopback起動と未許可read拒否がPASS。一時copyは削除した。
- IAB実UI: 1280×720/390×844で計8ケース。実repoの宣言24行・関係evidence20行、fixtureのstatic8/instance9行・同URL別handler7/10行、unknown/unverified、図への復帰を維持。横overflowなし、console error/warn 0。
- 専門レビュー: 限定ALLOW、P1/P2なし。製品source/test、graph schema、source/IDE境界、CI構成の修正は不要だった。
- 保全: 開始時v4の31ファイル、v3の24ファイル、固定入力等140件、過去の完了/親評価証拠は不変。今回の差分は本書とWeb manifest、lockfile、workspace overrideの4ファイルだけ。
- Companion: NOT_RUN（disabled）。人間初見評価0/NOT_RUN、#30 NOT_EVALUATED。今回の実Cursor再確認はNOT_RUN。過去の到達証拠を今回の実証に転用しない。
- 納品はローカル未commit。#31全体、hosted CI、merge/release/deploy/Issue closeの完了を意味しない。

実UI確認用のloopback helperは実repo `http://127.0.0.1:5210/`、fixture `http://127.0.0.1:5211/`。明示許可を伴うsession URLは今回の証拠directoryのprivateファイルに保存し、本文や画面へsecretを記載しない。再起動は既存#56の手順を使い、停止は今回の `stop-previews.cjs` を使う。監査・依存経路・公式metadata・画面・保全・hashの正本は今回の `final-artifact-binding.json`。
