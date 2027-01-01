# CodebaseCanvas

AI が生成・変更するコードを、人間が理解できる構造の地図にするプロジェクトです。
最初の対象は、既存 TypeScript/NestJS を引き継ぐバックエンドエンジニアです。

## 現在の状態

CLI解析とgraph生成、Module / I/O Flowの段階的探索、関係の両端表示、根拠確認、ノード・関係Contextコピーをローカル試用できます。任意のloopback helperを起動し、UIで明示許可すると現在sourceのbounded previewと対応するCursor起動を使えます。
[公開Web](https://codebasecanvas.einstein-4s-1110.workers.dev/) でサンプルと手元のgraphを開けます。調査時間の比較は[AIによる試験](docs/validation/ISSUE_56_AI.md)です。人間の初見評価は未実施です。内蔵LLM、クラウドbackend、認証、データベースはありません。

**使い始める手順は[ローカル試用の入口](docs/LOCAL_TRIAL.md)にまとめています。** 初回準備、対象root指定、graph選択、source許可、終了・再開・再解析まで辿れます。

ブラウザで **Try the NestJS sample** を押すと、CLIやローカルファイルの許可なしで手定義のサンプルを試せます。検索欄で `GET /users` を開くと、同じルートの2つのハンドラを行番号で区別できます。**Direct impact** で直接の依存を確認し、**Preview Markdown** でコピー内容を確認できます。

通常の出力は `0.1.1`、`analyze --catalog` は宣言一覧付きの `0.1.2`、`analyze --trace` は呼び出し・カラム調査用の `0.1.3`、`analyze --cycles` はトレースと循環調査を含む `0.1.4` です。同じ版のWebは全形式と既存の `0.1` ファイルを読み込めます。旧Webは新しい形式を拒否します。

自分のプロジェクトを解析する前に、対象リポジトリで `.codebasecanvas/` をGit管理から除外してください。CLIは対象の `.gitignore` を変更しません。生成物には構造・識別子・ファイルのSHA-256が含まれます。

[今回の変更と初見評価の手順](docs/validation/ISSUE_56_REVIEW.md) に対応範囲と制約をまとめています。

ローカル試用の流れを示します。

```text
ローカル NestJS リポジトリ
  → Rust/Oxc CLI
  → .codebasecanvas/graph.json
  → ブラウザでファイル選択
  → Canvas・根拠確認・Context コピー
```

解析と graph データはローカルに留め、サーバーへアップロードしない設計です。Web UI は選択した JSON をブラウザメモリで検証し、保存や送信を行いません。
公開Webは [Cloudflare Workers Static Assets](docs/DEPLOYMENT.md) で配信します。手元のソースを確認する機能はローカル版を使用してください。

## AIに渡す依存関係を絞る

信頼するCodebaseCanvasのチェックアウトで、初回も更新時も同じコマンドを実行します。更新時は先に利用するリビジョンに切り替えます。Rustの指定は `rust-toolchain.toml` にあり、Ruby構文解析ライブラリのビルドにCコンパイラも必要です。Ruby本体や解析対象プロジェクトの依存インストールは不要です。

```sh
sh scripts/install-cli.sh
codebasecanvas --version
codebasecanvas mermaid examples/nestjs-sample
codebasecanvas mermaid examples/nestjs-sample --focus AuthService
codebasecanvas mermaid examples/nestjs-sample --focus AuthController --view summary
codebasecanvas mermaid examples/nestjs-sample --focus AuthService --view impact
codebasecanvas mermaid examples/nestjs-sample --focus 'POST /auth/login'
```

自分のリポジトリでは `examples/nestjs-sample` を対象のパスに置き換えます。CLIは毎回ローカルで解析し、標準出力にMermaidの `flowchart LR` を返します。ファイルは保存しません。Webを使う場合は `codebasecanvas analyze /path/to/repo` の後に `.codebasecanvas/graph.json` を選択します。

- 全体は静的なModule import、`--focus` は対象の直接関係と、import先や要求tokenの明示的な登録を表示します。名前・完全修飾名・`相対パス:行::名前`・正規IDで完全一致検索します。複数候補があれば自動選択しません。
- まず図から調査箇所を絞り、必要な根拠はWebの **Inspect → Copy Context** やソースで確認します。**Find symbols in a question** は空白や引用符で区切ったクラス名・修飾メソッド名・ルートをまとめて探せます。質問文はタブ内で処理します。
- 図は最大24ノード・32辺・対象の注記8件・16,000バイトです。ラベルは先頭100文字までで、一部記号は `_u…_` に置換します。図の `%%` コメントで省略・診断・未解決の構文を確認してください。描画するとコメントは見えません。要求tokenや呼び出し構文から実行先は確定できません。エラー診断があれば部分解析です。

### Git差分と間接的な依存元

対象リポジトリのルートで実行します。Gitの処理は呼び出し側で行います。

```sh
git diff --no-renames --name-only -z HEAD -- | codebasecanvas changes .
codebasecanvas mermaid . --focus UserRepository --view transitive
```

`changes` はNUL区切りのリポジトリ相対パスを読み、現在のグラフ内で変更ファイルに所属する全宣言を深さ0、依存元を深さ1〜4としてJSONで返します。登録・所有・importも含みます。循環では最短距離を採用します。削除済み・対応外のファイルは `unknownFiles` に残ります。上限は入力1 MiB、4,096パス、表示256宣言で、`omitted` と `depthLimitReached` で打ち切りを確認します。空入力、絶対パス、改行区切りは拒否します。

未追跡は `git ls-files -z --others --exclude-standard` の出力で別途調べられます。変更前にしか存在しない関係や個々の変更行までは復元できません。テストの省略判断には使えません。

### 循環依存と変更影響を調べる

```sh
codebasecanvas analyze . --cycles
codebasecanvas mermaid . --view cycles
codebasecanvas mermaid . --view cycles --focus AuthModule
codebasecanvas mermaid . --view cycles --focus 'calls:Tree.walk'
codebasecanvas mermaid . --view condensed --focus modules:
codebasecanvas mermaid . --view cuts --focus files:
codebasecanvas mermaid . --view cycle-impact --focus 'src/db.ts -> src/api.ts'
git diff --no-renames --name-only -z HEAD -- | codebasecanvas changes . --cycles
codebasecanvas cycle-diff . < ../baseline/.codebasecanvas/graph.json
```

Webで `graph.json` を選び **Dependency cycles** を開きます。調べたい層を選び、ファイル名や宣言名で検索します。グループを開くと内部の辺と外部への依存、外部からの依存を記述行付きで確認できます。**Unknown sites** は不明な理由と位置、**Articulation points** は向きを無視したときに分断を生じる頂点です。

- `files:` は静的な相対import（型・副作用を含む）、`modules:` はNestJSのModule imports、`tokens:` は要求されたクラス、`calls:` は直接呼び出し、`typed:` は宣言型から得た候補を加えた呼び出しです。再export、動的import、実行時のDIや動的ディスパッチを補完しません。設定継承等で物理的な記述のみ照合できる場合は `written` と表示し、その層の集計全体を候補とします。結合は `UNKNOWN` として理由を残します。Module層の不明箇所には `imports` とモジュール全体の診断を含めます。`providers`・`controllers`・`exports` だけの問題は通常のグラフの診断で確認できます。
- NodeNextやCommonJSなど、単一のルート設定で相対指定の `.js` が存在しないときは、設定と所属を確認でき、同名の宣言ファイルがなく `.ts` または `.tsx` が一意に一致した場合だけ `written` に元の表記と行を残します。実行時の解決は不明です。
- 各層で相互到達できる集合と自己ループを列挙します。`cycles` のフォーカスにはリポジトリ相対パスか宣言名を指定します。同名の識別子は `modules:src/a.ts::AModule` のように限定してください。最短閉路の一例と集合の大きさを示します。自己再帰や相互再帰を障害とは判定しません。`condensed` は各集合を1頂点にまとめた有向非巡回グラフです。
- `cycle-impact` は変更元を先に、調べたい依存元を後に指定します。この2点間の影響図は変更元から依存元に向かう順で、`L` は矢印の終点にある記述の行です。循環図は参照先に向かう順で、`L` は始点にある記述の行です。相対importでは文字列、Moduleでは参照した識別子を指します。一つだけ指定すると到達できる依存元を最短距離順に表示します。図は24頂点、32辺、16 KBまでで、打ち切りを明記します。
- `changes --cycles` は通常の出力に層ごとの全深度の最短距離と所属グループを追加します（表示は各256件まで）。`cycle-diff` は比較元コミットの別作業コピーで同じCLIの `analyze --cycles` を実行して保存したJSON（64 MiBまで）を標準入力から読み、現在のソースと比較します。`added` と `noLongerObserved` はメンバー集合の差です。名前変更・分割や解析漏れでも変化するため、未観測は解消の証明になりません。
- MCP `dependency_diagram` の `view` と `focus` も同じ指定です。`cycles` と `cycle-impact` で `detail: "compact"` を指定すると、各辺の説明の重複を省き、最短閉路に出ない強連結成分のメンバーも表示上限まで補足します。未解決の構文は両端のファイルから各1例を優先し、残件数を示します。物理ファイルを確認できて結合が不明な場合は `UNKNOWN binding` として理由ごとにファイル名と行番号の組を重複なく数え、位置の例も表示します。距離は観測した構文に限ります。対象を指定した `cycles` では `detail: "path"` で閉路外のメンバーを件数だけにできます。省略時は `full` です。`brief` と自動フックは通常 `compact`、最短閉路だけの問い合わせと判定したときは `path` を選び、構文の根拠と解析範囲の診断を分けて示します。`@Module` の `imports` を調べる意図が明確な場合は、末尾が `Module` ではないクラスも「〜の変更」など端点を示す指定から識別します。モジュールを確認できない場合もDIトークンの図に切り替えません。自動フックの有効時は「AuthModule の循環依存は？」「`src/db.ts` を変更した場合の `src/api.ts` への影響は？」等で結果を添えます。質問からの方向の推定に誤りがあれば明示的に指定してください。解析範囲外や経路を検出できない場合は `UNKNOWN` として扱います。

### 関数からカラムまで辿る

```sh
codebasecanvas analyze . --trace
codebasecanvas mermaid . --view trace --focus AuthController.login
codebasecanvas mermaid . --view trace --focus 'GET /users'
codebasecanvas mermaid . --view trace --focus User.email
codebasecanvas mermaid . --view calls --focus AuthService.login
codebasecanvas mermaid . --view columns --focus User.email
git diff --no-renames --name-only -z HEAD | codebasecanvas changes . --trace
```

Webの **Calls and columns** で関数、列、ファイル、操作を検索します。シンボルを押して **Used by** から呼び出し元、**Uses** から利用先を辿れます。**Unknown only** にすると未解決の理由と位置が残ります。従来の **Call sites** は同じクラス内の解析件数です。MCPは `{"view":"trace","focus":"User.email"}` を指定します。直接の呼び出しには `calls`、直接の論理列・クエリ調査には `columns` が使えます。`direct` では両方をまとめて確認できます。いずれもノードに宣言位置、矢印に呼び出し元での操作・キーの行番号をまとめます。自動提示では質問内にスキーマ名や別種の調査用語が含まれていても関係を見落とさないよう `direct` を使い、APIからの経路や値の伝播には `trace` を使います。複数の候補があれば `src/users.ts::UsersService.find` などファイルを指定してください。図のコメントは根拠のファイルと行、UNKNOWN、最大4段の追跡や件数による省略を示します。設定済みの質問フックでは「UserService.find が呼ぶ関数は？」「User.email はどこで検索条件に使われている？」のように対象を指定できます。

- TypeScriptは名前のあるトップレベル関数、関数式・アロー変数、クラスの直接呼び出しと、コンストラクタのプロパティに書かれた型のメソッド宣言を調べます。DIの宣言型への参照は `typed_call` です。直接参照の図ではコンストラクタのフィールド名と型名の各行、引数のデコレーター有無、名前付きimportの相対指定と宣言行、呼び出しに記述された実引数の個数も表示します。展開引数は記述上1個と数え、実行時の個数は不明です。複数行にまたがるメソッド呼び出しは受け手の開始行とメソッド名の行が異なる場合に `callee L` を付けます。直接参照の図がエスケープ後に16,000バイトを超える場合は行単位で打ち切り、`UNKNOWN partial output` と表示します。プロバイダの差し替え、継承、動的な添字、コールバックの実行先を確定しません。アロー関数が外側の `this` を使う場合、記述位置と一致する宣言を併記しても実行有無は不明です。外側のメソッドからの直接呼び出しには含めません。`UNKNOWN repository coverage` はリポジトリ全体の調査漏れの可能性を示し、最初のエラーのコード・記録された位置と件数を添えます。表示上限による省略と個別の結合の不明は別に表示します。直接参照の図ではトップレベル関数の先頭3引数まで、識別子が明示されていれば位置と名前も示します。引数は `#1`、プロパティは `#1.email`、戻り値は `#result` で区別し、直接の受け渡しを記録します。同じ引数の利用が単一の直接呼び出し・戻り値の範囲に収まる場合だけ値を追います。変換、複数箇所での使用、ループ、別名や変更の可能性がある場合は値の由来を不明とします。
- `tsconfig.json` の `extends` 先が分からず結合を確定できない場合も、対象内の相対importと同じパスの直接export、呼び出しの記述、ORMのキーと同名宣言を確認できれば、直接参照の図に `WRITTEN` と出典を表示します。`UNKNOWN import binding UnsupportedConfig and project ownership` は、設定による参照先や所属を判定できないという意味です。ルート直下の参照先JSONがすべて欠けたソースだけの構成では、空の `files`・`include` を所属の根拠にせず、明示的な除外を守って表記のみを照合します。別設定が存在する場合や参照の境界が不明な場合は併記しません。これらは矢印や変更影響の経路に含めません。入れ子の設定や仮想ルートをまたいで宣言を探しません。相対パスの空白はそのまま照合します。単独のルート設定で `paths` や `baseUrl` の参照先が解析範囲外の場合も、参照先のコードを開かずに、対象ファイルに書かれた ORM の import と操作を `WRITTEN` で示せる場合があります。別名の解決と実際の接続先は不明です。
- 単一のPrismaスキーマと直接のPrismaClientまたは直接継承したクラス、TypeORMのRepository・Entity・Column等を調べます。対象は明示された where、select、data、orderBy等のキーです。TypeORM の `select: ["id"]` などは、配列要素の位置を `string projection item` としてオブジェクトのキーと区別します。呼び出し元の `this` から始まる式も表示します。配列や対応する論理条件の内側のキーには `in array or condition group` と表示します。ORM操作の行は注記の L、各キーの行はその観測の位置です。saveやupsertでは挿入と更新のどちらになるか不明です。Prismaでは組み込み型と宣言された列挙型を `scalar` と `enum` に分け、配列には `list` を付けます。型を特定できないフィールドは不明です。Prismaの単純な識別子やそれをハイフンでつないだ物理名の `@map` と `@@map`、TypeORMの明記されたテーブル・列名を扱います。実DB、暗黙の列、命名規則による変換、複雑なネストや動的クエリは確認できません。
- Railsは静的なルート・アクション、単純なActive Record構文、明示的な self.table_name と db/schema.rb の対応、db/migrate 配下の代表的なカラム変更を扱います。名前空間やネストした同名定数がある場合はモデルを確定しません。SQLは単一テーブルの単純なSELECT、INSERT、UPDATE、DELETE、ALTER TABLEを対象とし、JOINや式、方言依存の構文は不明です。物理名の一致による移行影響は調査候補です。図では点線、Webでは `Possible name match`、`changes --trace` では `traceCandidates` に分けます。複数の同名ルートは `config/routes.rb:2::GET /users` のように宣言位置を指定します。同じDBへの接続や実行を証明しません。
- 追跡時は通常の入力に加えてリポジトリ内の .sql、Railsの設定・モデル・コントローラー・サービス・スキーマ・移行ファイルを読みます。SQL・Rubyは1件4 MiBまで。超過や安全に取得できない場合はエラーです。通常の changes はこの追加解析を行いません。--catalog とは同時指定できません。動的な経路や削除されたコードを含む影響範囲をすべて取得する保証はありません。

### TypeScript・Next.js・Railsの宣言を探す

```sh
codebasecanvas analyze . --catalog
codebasecanvas mermaid . --view catalog --focus config/routes.rb
codebasecanvas mermaid . --view catalog --focus UsersController.show
```

Webの **Declaration catalog** でファイル名・ルート・宣言名を絞り込み、対象名を押して関連する宣言を探します。**Unknown only** は構文を解決できなかった位置を表示します。依存ノードのないプロジェクトでも一覧を開けます。通常のグラフはNestJS中心で、宣言の一致だけから辺を生成しません。

- TS/TSXのトップレベルの関数、関数式・アロー関数の変数、クラス、型別名、interface、静的importの指定子を記録します。すべての呼び出し先や再exportの追跡には対応していません。
- Next.jsは `app` と `src/app` の `page`、`route` の直接export、`pages` と `src/pages` の既定exportを対象にします。動的セグメントは宣言のまま残します。ファイル規約による候補で、設定による書き換えや実際の配信先は不明です。
- Railsはルート直下の `config/routes.rb`、`app/controllers/**/*.rb`、`app/models/**/*.rb` を静的に読みます。リテラルのHTTPルート、単純なnamespace、同名のコントローラーメソッド、関連付けマクロとresource宣言を記録します。動的ルート・条件分岐や関連付けオプションは不明です。resource展開、公開可否やautoloadの証明は行いません。Rubyファイルは1件4 MiBまでで、ローカルプレビューの許可対象外です。

### 分からない箇所を確認する

- `summary` の `confirmed direct module registrations` は、解析対象の中で `providers` または `controllers` に対象を直接登録すると確認できたモジュール数です。表示を省略した登録も数え、再公開だけのモジュールは除きます。0件でも動的な登録の有無は不明です。
- モジュールの未解決項目は、原因を一つのフィールドに絞れるときに `imports` などのフィールド名を添えます。同じモジュールの同じ行で複数のフィールドが同じ診断を出した場合は、フィールド名を推測しません。
- `type annotation not shown` は型注釈をこの図に表示できない場合に出ます。`DI token unresolved` には要求先を解決できなかった引数を宣言順の番号で示します。たとえば `arg2 L15 config:Configuration` と `DI token unresolved: arg2` があれば、15行目の第2引数の型名は確認でき、実行時の注入先は不明です。
- `UNKNOWN focus` は選択した宣言、その直下のメソッド、または選択したルートのハンドラの診断です。たとえば `unsupported_call_computed_target src/users.ts:42` なら、42行目の動的な呼び出し先が不明です。同じメソッドで同じ理由の呼び出しが複数ある場合は最初の行と件数を示します。Web の **What remains unknown** で理由と位置を確認できます。
- `UNKNOWN file only` は同じファイルにある、対象への帰属が不明な診断です。図では対象に関する診断を別枠で最大4件、残りは件数で示します。`UNKNOWN snapshot` は Rails 未解析や解析エラーなど全体の注意点です。`omitted` は表示上の省略です。診断や辺が0件でも依存がないとは断定できません。
- NestJS のコンストラクタで `@Inject(Token)` の単一引数が一意なクラス値に解決できるときは、その要求先を記録します。文字列、式、型だけの参照、出自不明のデコレータは未解決のままにし、別の型注釈から補いません。実際に注入された実装は不明です。
- `config/routes.rb` がある場合は Rails の解析範囲が不明であることを記録します。Rubyの静的な宣言は `--catalog` で別途確認できます。プロジェクトのRubyコードは実行しません。混在プロジェクトでは TypeScript の結果を引き続き確認できます。[対応計画](docs/FUTURE_ROADMAP.md)

- コンストラクタで要求先が不明なときは引数番号と診断コードを示します。単純な `forwardRef` のコールバックや `provide` と `useClass` 等の識別子は観測情報です。実行時の結合は不明です。別名が適用されず、`baseUrl` 配下に対象scopeが存在しないと確認できる場合に限り、設定付きのscoped packageを外部指定子として扱います。ルート設定がない場合も、`typeorm`、`@nestjs/typeorm`、`@prisma/client` の解決では解析対象ファイルの親ディレクトリに入れ子の設定があると所属を不明にします。`typeorm` は同じ所属・別名検査に加えて、`baseUrl` 直下に同名ディレクトリ、TS・JS・宣言ファイル、JSONなどが存在しないことを確認します。プロジェクトの `references` は追跡せず、範囲外の参照を警告に残します。その設定がある場合はローカルの相対importを未解決とします。参照パスがすべて対象ルートの外側かつ祖先以外で、ルート設定の入力範囲と確認できるファイルのみ、親設定や別名が介在しないscoped packageの指定子を区別します。除外指定では `**/*.spec.ts` や `**/*spec.ts` のような固定の接尾辞と、ルート直下の `scratch-*.ts` のようにファイル名の途中に1つのワイルドカードを持つ形式も扱えます。明示的な `files`、単純なディレクトリや `dir/**/*`・`dir/**/*.ts`・`dir/**/*.tsx`・`dir/**/*.d.ts`、上記の除外指定以外の複雑なパターン、入れ子の設定など、対象範囲が不明な構成では判定を控えます。

### Codex・Claude Code での自動先読み（Unix、プロジェクトごとに任意）

CLI のインストール後、信頼できるプロジェクトのルートで次のコマンドを実行します。既定では設定のプレビューを表示します。

```sh
codebasecanvas init . --client both --auto
```

片方だけ設定する場合は `both` を `codex` または `claude` に替えます。インストール先は既定で `~/.cargo/bin` です。`CARGO_INSTALL_ROOT` または `CARGO_HOME` で変えられます。更新時は同じ場所に入れ、クライアントを再起動します。設定後に次のコマンドでモードやパス変更、設定ファイルの異常を確認できます。診断はクライアントを起動せず、ログインや信頼状態は確認しません。

```sh
codebasecanvas doctor .
```

既存の `--auto` 設定もCLIの更新後は対象の質問で `trace` を選びます。識別子、相対パス、ルート名、SQL・Rubyのファイル名、テーブル・カラム名や引数の識別子などが質問とともに外部のモデルに渡る可能性があります。共有してよいプロジェクトだけで、利用するクライアントのコマンドに `--write` を付けます。自動先読みではリポジトリ由来の文言がモデルのコンテキストに入ります。信頼できないリポジトリや変更を調べる場合は、手動の `brief` で内容を確認してください。

```sh
codebasecanvas init . --client both --auto --write
```

[Codex](https://developers.openai.com/codex/hooks/) は `.codex/hooks.json`、[Claude Code](https://code.claude.com/docs/en/hooks) は `.claude/settings.local.json` に `UserPromptSubmit` を新規作成します。既存ファイルは変更しません。両方の作成は1件ずつ行います。途中で失敗した場合は原因を直して同じコマンドを再実行してください。`--client both` では内容が完全に同じファイルはそのままにして、残りを作成します。異なる内容があると停止します。設定がある場合はプレビューのフックを該当の配列に追加してください。設定にはマシン固有の絶対パスが入るため、Git に含めないでください。設定後はクライアントを開き直します。解除するにはこのフックの項目だけを削除します。

Codex ではプロジェクトの信頼とフックの信頼が別です。`/hooks` → `UserPromptSubmit` でコマンドの絶対パスと対象を確認し、意図したフックだけを信頼してください。設定変更時にも再確認が必要です。Claude Code ではプロジェクトのローカル設定とフックが有効なことを確認します。

既定では `cbc AuthService の依存を調べて` や `cbc POST /auth/login のハンドラは？` のように質問の冒頭に `cbc ` を付けます。毎回の入力を省く場合は、初回のプレビューと書き込みの両方に `--auto` を追加します。たとえば `codebasecanvas init . --client codex --auto --write` です。英訳・翻訳・校正など既知の依頼は除外します。意図を完全には区別できず、調査以外でも起動することがあります。

`AuthServiceとUsersServiceの依存は？` のような助詞付きの質問や、クラス名・宣言上のルートを引用符で区切った質問に対して、同じ CLI のローカル MCP が最新の保存済みファイルから根拠を取得します。追加の MCP 登録や常駐プロセスは不要です。質問文は図に含めません。通常の質問に対象がなければ先読みを省きます。引用内の名称やパスは助詞で分割しません。非ASCIIクラス名は `brief --focus` で明示してください。複数候補や照合失敗時は対象を推測せず、不明と伝えます。イベントは64 KiB、質問は16 KiBまで、フック設定のタイムアウトは10秒です。時間超過や無効な入力で先読みできなかった場合は手動で確認してください。手動のツール呼び出しを併用するには下記のローカル MCP を設定します。

コントローラやHTTPルートを指定してコンストラクタ引数を尋ねると、フックは質問に応じて `signature` または `routes` を選びます。例えば「AuthController のコンストラクタ引数と登録元は？」では、全メソッドの呼び出しを省き、引数名・型名・登録箇所を優先します。HTTPルートと登録を同時に尋ねた場合などは、複数の宣言を含む表示を使います。JSONのみを指定した質問では、書式を守るようクライアントに伝えます。フックによる回答の生成・変換や、クライアントの追加調査の禁止は行いません。

### クラス名・HTTPルートが分かる質問の先読み

`brief` は標準入力の質問とローカルMCPで取得した図を一緒に標準出力へ書き出します。質問ごとに同じ実行ファイルの `mcp` を子プロセスとして起動し、同じスナップショットで `dependency_diagram` を対象ごとに1回呼びます。モデル呼び出しや外部送信は行いません。対話の途中でツールを選ぶ往復を省きたい場合に使います。

```sh
printf '%s\n' 'AuthService の直接の依存を行番号付きで教えて' | codebasecanvas brief examples/nestjs-sample
```

対象プロジェクトのルートで、上記のディレクトリを `.` に変えて実行します。内容と共有先を確認し、出力を新しいCodexまたはClaude Codeの入力に貼り付けてください。最大4件の異なる対象を指定できます。例は `AuthController`、`AuthService.login`、`src/users/users.controller.ts:7::GET /users`、正規ID、または `GET /users/:id` のような宣言どおりの HTTP メソッドとパスです。URLのクエリや実際のIDから宣言を推測しません。曖昧な名前は `mermaid --focus` で候補を確認し、位置やIDで再指定します。`direct` はルート以外の同名候補が4件以内なら `UNKNOWN ambiguous selector` を明記して個別に示します。追跡経路の起点は選びません。追跡ビューの未検出は不明の図で返します。対象のエラー時や図の合計が16,000バイトを超える場合は部分的な図を渡しません。空入力や16 KiBを超える質問もエラーになります。クラスをまたぐ調査や連続した質問では下記のMCPを利用できます。

### ローカルMCP

stdioに対応した信頼できるクライアントに、実行ファイルと対象ディレクトリの絶対パスを設定します。`mcpServers` 形式の設定例です。

```json
{
  "mcpServers": {
    "codebasecanvas": {
      "command": "/absolute/path/to/codebasecanvas",
      "args": ["mcp", "/absolute/path/to/repo"]
    }
  }
}
```

[MCP 2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) の `dependency_diagram` を使います。1行の宣言位置が既知ならその行を直接読みます。複数の関係を追うときは下表の入力で調べ、必要な宣言と行番号が揃えばそのまま引用し、不足分だけソースで確認します。Webの **Inspect → Investigate with local MCP** には、Controller、Service、Repositoryの正規IDを使う入力例があります。

| 調べたいこと | MCP入力 |
|---|---|
| Module間のimport | `{}` |
| 静的ルート、ハンドラ、コンストラクタ引数と型、登録・公開の宣言 | `{"focus":"AuthController"}` |
| コントローラのコンストラクタ引数と直接登録の根拠 | `{"focus":"AuthController","view":"signature"}` |
| HTTPデコレータ・ハンドラ・所有クラスとコンストラクタの宣言 | `{"focus":"POST /auth/login","view":"routes"}` |
| 直接の依存元や登録元 | `{"focus":"AuthService","view":"impact"}` |
| 最大4段の依存元 | `{"focus":"UserRepository","view":"transitive"}` |
| 宣言一覧の完全一致 | `{"view":"catalog","focus":"config/routes.rb"}` |
| 従来の隣接関係と登録先 | `{"focus":"AuthService","view":"graph"}` |
| 編集後に同じルートから再取得 | `{"focus":"AuthService","refresh":true}` |

CLIの既定は `graph`、MCPの既定は `summary`。指定したController、Service、Repositoryを要約し、その他の対象は隣接関係を表示します。`impact` は直接入辺のみを対象にします。型引数を省いた型名と `this.x.y` は構文上の観測です。明示した `exports: []` は空と記載します。記載のない公開関係、実際に注入される実装、実行時の経路は未確定です。行番号は宣言元の相対ファイル内で1始まりです。エスケープ・省略されたラベルは原文で確認してください。

`codebasecanvas mermaid . --view routes --focus AuthController.login` のようにCLIからも宣言を取得できます。`routes` と `signature` はController、所有メソッド、HTTPルートのいずれかを指定して使います。HTTPの行はメソッドのデコレータ、ハンドラの行はメソッド名を指します。引数名と型を表示できる場合の行は引数名の位置です。`controllers entry` はモジュール内の登録要素の位置を指します。出力上限を超えた部分や、表示用にラベルを変換した部分には `UNKNOWN` を示します。

未解決のimportでも、同一プロジェクトの静的な `controllers` 要素と、import指定に対応するTSファイルの明示的なクラスexportを照合できた場合は `signature` と `summary` に構文上の根拠を併記します。対象はルート設定の所属を確認できる相対指定と、パスの再割当がない `baseUrl` の直接指定の一部、`"paths": {"@/*": ["./src/*"]}` のように接頭辞が1つで対応するディレクトリも1つの設定です。明示的な `.ts`・`.tsx`、`.js` に対応する `.ts`、拡張子なしまたは `.controller` への `.ts` 補完だけを扱います。この観測は `import binding UNKNOWN` として残し、グラフの辺や確認済みの登録数には加えません。

ルートの設定への所属を調べる際、`exclude` の `dir/*` と `dir/**/*` はそのディレクトリ配下のファイルとサブディレクトリを除外します。この判定にはパスだけを使い、大小文字だけが違う場合も所属を確定しません。解析時のファイル検出範囲は変わりません。この扱いを `include` の `dir/*` には適用しません。`exclude` の `**/dist` のような固定名は、ルートを含む任意の階層でパス要素全体と照合します。`include` の `**/*.ts`・`**/*.tsx`・`**/*.d.ts` はルートから指定拡張子で照合します。明示した `include` に宣言ファイル（相対パスの `.d.ts`）だけの `files` を併記した場合、宣言ファイルをたどらず `include` の範囲だけを判定します。`exclude` は `**/*.spec*` のような名前の部分一致や `packages/*/dist` のように1階層だけが可変の除外にも対応します。

ルートの `tsconfig.json` に `extends` と `compilerOptions.rootDirs` のどちらか一方がある場合も、`@nestjs/common` から直接importした識別子とデコレータの対応を確認できれば、`summary`・`routes`・`signature` でクラス・引数・リテラルのHTTP宣言を表示できます。`moduleSuffixes` の指定や別ディレクトリへの設定ファイルのリンクがある場合は対象外です。

`rootDirs` ではプロジェクト参照がなく、ルートの設定への所属を確認できるファイルだけを対象にします。モジュールの `controllers` 配列は同一ファイル内の参照、または作業範囲内の相対importと明示的なexportの一致を示します。継承先の設定を読んだり、`rootDirs` の別ディレクトリから対応ファイルを補ったりしません。実際の参照先が変わり得るため、役割は `UNKNOWN NESTJS_ROLE_UNRESOLVED` と設定名を表示し、保存グラフに推測したルートや登録の辺を作りません。同一のHTTP動詞・パスに複数の候補があれば、クラス名とメソッド名で絞り込んでください。

最初の要求時に解析し、Unix ではツール呼び出しごとに更新します。編集がないと分かっている場合だけ `refresh: false` で前回の結果を再利用できます。取得済みのスナップショットにない `catalog` または `trace` を要求する場合は更新が必要です。Unix 以外では初回の結果を再利用するため、変更後はサーバーを再起動してください。Unixでは起動時のディレクトリを保持し、更新の前後に実体を照合します。同一ユーザーが同時に行うファイル移動の隔離は提供しません。更新時にはファイルを再検出して内容を照合し、パスと指紋が一致するファイルのResolverの構文・束縛情報を再利用します。ファイル間の解決と各認識器、graph検証は毎回やり直します。更新失敗時は古い結果を破棄します。改行を含む1メッセージの上限は64 KiBです。ツールから解析ルートやコマンドは指定できません。

サーバーはネットワーク待受・外部送信を行いません。利用するクライアントによっては、応答が外部のAIに送られます。パス、識別子、ルート名などの共有可否を確認し、ラベルを命令として扱わないでください。公開WebにMCPサーバーは含まれません。

## セットアップ

必要環境: Node.js 24.2.0 以上の 24.x、pnpm 11.8.0、rustup、Git。
ローカル試用版では、この作業ツリーのルートから以下を実行します。Rust は `rust-toolchain.toml` の 1.96.0 を使用します。

```sh
npm install --global pnpm@11.8.0
pnpm install --frozen-lockfile --ignore-scripts
cargo build --workspace --locked
pnpm web:typecheck
pnpm web:build
```

初回の Cargo 実行時に rustup が指定 toolchain と rustfmt/clippy を取得します。
初回は `pnpm run ci` より先に上記の `pnpm install --frozen-lockfile --ignore-scripts` を実行します。pnpm がスクリプト開始前に自動インストールすると、依存のビルド許可を求めて止まることがあります。
`Cargo.lock` と `pnpm-lock.yaml` をリポジトリで管理します。

## 開発コマンド

すべてリポジトリのルートから実行します。実コマンドの正本は [AGENTS.md](AGENTS.md) です。

| 目的 | コマンド |
|---|---|
| 完全検証（依存 install + Chromium + Rust/Web/fixture/E2E） | `pnpm run ci` |
| PR 検証（現在は完全検証へ委譲） | `pnpm run ci-pr` |
| Web 開発サーバー | `pnpm web:dev` |
| Fixture 型検査 | `pnpm fixture:typecheck` |
| Web 契約テスト | `pnpm web:test` |
| Web 型検査 | `pnpm web:typecheck` |
| Web 本番ビルド | `pnpm web:build` |
| ビルド済み Web の確認 | `pnpm web:preview` |
| Static Assets の deploy dry-run | `pnpm web:deploy:check` |
| 現行 CLI と初期 Module 図の[性能計測](docs/POC_BENCHMARK.md)（固定の公開サンプルを取得） | `pnpm bench:poc` |
| Rust ビルド | `cargo build --workspace --locked` |
| Rust フォーマット確認 | `cargo fmt --all --check` |
| Rust lint | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Rust test runner | `cargo test --workspace --locked` |
| Discovery 対象テスト | `cargo test --workspace --locked -p codebasecanvas-analyzer discovery` |

`pnpm web:dev` 後に [開発画面](http://127.0.0.1:5173) を開きます。
preview は起動時にビルドしてから [確認画面](http://127.0.0.1:4173) を開きます。
ポート使用中は別ポートへ自動変更せずエラーになります。終了は Ctrl+C です。
`web:build` は Cloudflare Vite plugin で `apps/web/dist/` に client HTML/JS/CSS と生成 `wrangler.json` を作り、公開assetと禁止bindingを検査します。`web:preview` はそのbuildを作り直してからCloudflare pluginのloopback previewを起動します。`web:deploy:check` は同じbuildを検査してWranglerの `--dry-run` のみを実行します。固定依存の版は`apps/web/package.json`とlockfileを正本にします。

実deployと公開後確認は別工程です。入力設定、生成設定、認証時点、将来のdeploy command、公開後の確認項目は [静的配信手順](docs/DEPLOYMENT.md) に記載します。Cloudflareが配る製品のHTML/JS/CSSと、利用者がFile APIで選ぶGraphは別です。Graphのupload/API/storage機能はありませんが、静的ページへの通常requestは発生します。

Rust と Web は共通 JSON ケースで契約を検証します。CLI は #17 の pipeline で既存の TypeScript/NestJS、calls、Prisma 解析を接続し、正規 `graph.json` を保存します。
`codebasecanvas --help` は成功し、`codebasecanvas analyze <repo>` は引数と repository を検証したうえで解析します。

Recognizer は `codebasecanvas_analyzer::GraphBuilder` に findings を追加し、`finish()` で `SystemGraph::validate` 済みの graph を受け取ります。`add_node`/`add_edge`/`add_diagnostic` は `Result` を返し、最初の失敗後は同じエラーで追加と `finish()` を失敗させます。同一内容の node/edge は evidence を統合し、矛盾・dangling edge・不正な evidence は失敗します。宣言nodeのIDは `node_id`、method/endpoint/external dependencyのIDは専用の `method_id`/`endpoint_id`/`external_id`、edgeは `edge_id` で生成します。
`typescript::extract_file` は Oxc で named class/interface/method と `contains` edge を抽出し、宣言の lexical scope・export metadata・AST evidence を保持します。anonymous class、computed method name、parse failureは推測でnode化せず、限定されたDiagnosticとして返します。
`web:e2e` は現checkoutのRust解析結果をproduction File入力へ渡し、Cloudflare plugin preview上のCanvas・Clipboard・拒否境界・SPA reloadをChromiumで確認します。

Issue #6 の discovery API (`codebasecanvas_analyzer::discovery::discover`) は、選択した root を canonicalize し、`.ts`/`.tsx`（`.d.ts`を除く）を root 相対 `/` 区切りで決定論的に列挙します。`.git`、`.codebasecanvas`、`node_modules`、`dist`、`build`、`coverage`、`.next`、generated directory は除外し、root 外・loop・除外先への symlink alias は取り込みません。`tsconfig.json` は root 直下だけ検出します。Resolver と Prisma はこの共有境界を用います。循環調査（`--cycles` と対応するMCPビュー）だけは `src/サブディレクトリ/build` 以下のTS/TSXも調べます。ルートのtsconfigが出力先をsrc以外の別の直下ディレクトリに明記し、継承・プロジェクト参照・仮想ルートがなく、対象ソースの所属と実パスを確認できる場合に限定します。`build` 直下や `src/build`、別プロジェクト、symlink経由は除外します。

## 構成と後続作業

| 場所 | 責務 |
|---|---|
| `crates/analyzer/` | Rust crate `codebasecanvas-analyzer` / binary `codebasecanvas`。CLI は #5、Oxc 能力確認は #7 |
| `apps/web/` | React/Vite SPA。graph 選択は #19、Canvas は #20 |
| `examples/nestjs-sample/` | #4 の NestJS source・手定義 expected graph・根拠 README |
| `docs/` | 製品・設計・graph 契約の文書 |

#3 の契約は [DATA_MODEL.md](docs/DATA_MODEL.md) と `contracts/cases.json` に定義しています。
#31 の基本 CI と #26 の `pnpm web:e2e` は同じ完全検証入口へ接続済みです。
Rust と Web はソースコードを共有せず、正規 JSON graph を境界とします。

`codebasecanvas analyze <repo>` で `<repo>/.codebasecanvas/graph.json` を生成し、Web の「Choose graph.json」で選択します。
手定義 fixture は独立した期待値であり、CLI の解析出力や失敗時の代替には使いません。
読み込み時に **Partial analysis** が出た場合、形式検証を通過していても解析エラーによる欠落があり得ます。**Snapshot analysis** で対象ファイルと診断を確認してください。カードの直接診断、メソッドの未解析呼び出し、画面に描かれていない既知の関係は別々に数えます。

graph は解析時点の snapshot なので、ソース変更後には CLI を再実行してファイルを再選択してください。

## 設計文書

- [製品概要](docs/README.md)
- [PRD](docs/PRD.md)
- [PoC スコープ](docs/MVP_SCOPE.md)
- [アーキテクチャ](docs/ARCHITECTURE.md)
- [Graph 契約](docs/DATA_MODEL.md)
- [PoC 実装計画](docs/POC_IMPLEMENTATION.md)
- [Agent 向け説明](docs/AI_AGENT_PROMPT.md)
- [将来のロードマップ](docs/FUTURE_ROADMAP.md)
- [v0.1 リリースまでの進め方 (#30)](docs/RELEASE_READINESS.md)
- [Oxc capability probe (#7)](docs/OXC_CAPABILITIES.md)

現在の着手順と完了条件は [Epic #1](https://github.com/albert-einshutoin/CodebaseCanvas/issues/1) と各 Issue を参照してください。
型と検証の入口・後続 Issue の責務は [契約の実装境界](docs/DATA_MODEL.md#wire-validation-and-ownership) を参照してください。

Fixture の意味・期待件数と変更規則は [fixture README](examples/nestjs-sample/README.md) を参照してください。期待 graph は Analyzer 出力の代替ではありません。

## CI の正本と後続の検証

`package.json` の `ci` が独立した完全検証の正本です。`ci:rust` と `ci:web` に分けた既存検証を順に実行し、失敗時に停止します。`ci-pr` は `ci` へ一方向委譲します。変更範囲 selector は未実装です。

GitHub Actions の `Rust / Web quality` は PR と main push で同じ入口を実行します。Ubuntu 24.04 の1環境、Node は `.node-version`、pnpm は `packageManager`、Rust は `rust-toolchain.toml` で固定します。Actions は commit SHA 固定、token は contents read、pnpm store のみ標準 cache、古い同一 PR run は中止します。必須 check に設定する場合は `Rust / Web quality` を選びます（branch protection の設定は別工程）。

#18 の構造回帰は通常の Rust test に、#26 の E2E はこの完全検証入口に接続済みです。#30 で対象 commit の hosted 結果を確認します。`pnpm audit` は独立した security check で、`ci` の build/test 成功とは分けて確認します。

## CLI 入出力の境界 (#5)

```sh
cargo run --locked -p codebasecanvas-analyzer -- --help
cargo run --locked -p codebasecanvas-analyzer -- analyze ./examples/nestjs-sample
```

help は終了コード 0、引数不正は 2、repository・解析・保存の fatal error は 1 です。正常な analyze は既存の全必須部品を適用し、validation と保存の成功後に source・schema・node・edge・diagnostic 件数と保存先を表示します。error diagnostic が残る場合は部分解析と明示します。詳細な順序・件数の定義・失敗境界は [analysis pipeline](docs/ANALYSIS_PIPELINE.md) を参照してください。

保存経路は `SystemGraph::to_json` で検証・正規化してから、固定の `.codebasecanvas/graph.json` に保存します。Unix (macOS/Linux) の directory-relative I/O で開いた root/output directory を使い、既存 output directory/target の symlink・非regular target を拒否します。temp は排他的に作成し権限0600、書込・sync完了後に同じdirectory内でatomic renameします。失敗時は旧 graph を保持しtempを削除し、削除も失敗した場合はそのエラーを報告します。非Unixは安全な保存の未対応エラーです。

symlink参照先への書込は行いません。検査後にtargetがsymlinkへ変わってもrenameはlink自体を置換します。root/output directoryのidentityを照合し、検出した差替えは失敗にします。ただし同一ユーザーが保存中にdirectory自体を移動し続ける状況や、同時writer同士の競合を隔離するsandbox/lockではありません。保存中はrepository/output directoryを移動・変更しないでください。atomic置換は途中JSONの公開を防ぐ保証であり、停電後のdirectory entryの永続性まで保証しません。

成功・再保存・warning・途中write失敗・symlink差替え・旧graph保護は、使い捨てdirectoryの合成graphで検証します。別途、使い捨てfixture sourceに対する実processのCLI解析と保存も検証します。ブラウザE2Eや実repo精度の証拠とは区別します。依存は引数処理の `clap`（独自parserを避ける）と、unsafe自作syscallを避ける `rustix`（Unix filesystemのみ）に限定します。
