# Issue #56: local source inspection (v4)

2026-10-25。対象は固定 graph に記録された宣言/evidence の明示的な読取と Cursor 移動。

| 方式 | privacy / security | portability / IDE実証 |
| --- | --- | --- |
| Browser File System Access | 明示directory許可、upload不要。ただしsymlinkのOS境界検査・IDE起動を同じ権限で実装できない | browser対応差あり、Cursorへ同一pathを渡せない |
| 個別file選択 | upload不要、root権限不要 | graph相対pathとのidentity証明とCursor位置移動ができない |
| 限定loopback helper | rootをCLIで明示指定、dirfd/no-follow、Host/Origin/secretの三重境界、memoryのみ | Unixのみ。macOS固定Cursor起動経路を引数配列で起動できる |

限定helperを採用する。クラウドbackend、汎用API、任意command/URI設定は追加しない。AGENTSのbackend禁止に対し、今回ユーザーが許可したsource/IDE専用のローカル読取機構として限定する。初期実装ではAnalyzer/schemaは変更しなかった。

## 契約と失敗条件（実装前）

- bindは127.0.0.1のみ。built assetとAPIを同じoriginで提供。Host完全一致、POST Origin完全一致、256bit起動secret必須。CORSなし。secretはfragmentからmemoryへ移しURLから削除。tab固有のrandom session IDとその連番を束縛し、他tabの遅延取消・読取・keepaliveを拒否する。連番は時刻に依存しない。
- rootは起動時の明示引数だけ。画面のAllowでも許可する。rootをAPIで変更不可。absolute root/secret/sourceはgraph、Copy Context、storageへ保存しない。
- graph pathを不信入力として検査。絶対path、空/.. /dot/hidden component、backslash、colon、control、非source拡張子、生成/依存directoryを拒否。全repo走査なし。
- rootと各directoryをdirfd + O_NOFOLLOWで辿り、通常fileのみ1MiB以内、UTF-8/NULなし。読取後にroot/path identityを再検証。symlinkはroot内向きも拒否。
- 応答は最大120行/64KiB。line不在はpreview不能と明示しfile-only Cursorを許す。endLine不在は対象開始行+前後contextと表示。範囲不在はエラー、別file/行へfallbackしない。
- 旧0.1はsource hashがないためsnapshotとの一致は未検証。mtimeから一致を断定しない。再読時のbyte変更、preview後の変更を検出し、変更時はIDE起動拒否・再読を要求。
- Cursorは固定native executable + app内cli.jsの単一経路。shellなし、--goto引数配列。子の終了statusと固定app processを確認し、タイムアウトはError。IDE不存在でもpreview利用可能。
- source panelはselection/view/scope世代に束縛し、変更・close・reimportでunmount/abort。非同期の古い応答は捨てる。Canvasのselection/cameraを変更しない。
- revoke/pagehideで権限破棄。helper停止で全権限を破棄。tab crash等では短いleaseの失効で破棄する。並行requestは順次処理。
- 同一ユーザーによるdirectory同時移動やCursorがpathを開く直前のOS競合は完全には隔離できない。読取/launch直前・後のidentity検査で検出可能な変更を拒否する。敵対する同一ユーザーprocessをsandbox化する機能ではない。

## 検証計画

悪性path/外部Origin・Host/未許可/revoke/symlink/oversize/encoding/行不在/変更を使い捨てdirectoryで確認する。UIは既存Playwright方式で図→source→Cursor要求→戻る、390×844/1280×720、古いread応答/再importを確認する。mockのlaunch引数と親の実Cursor証拠を分ける。親受入後に完全ローカル検証とauditを行う。

参照: [rustix openat](https://docs.rs/rustix/1.1.4/rustix/fs/fn.openat.html)、[OWASP CSRF Prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)。同一origin検証とsecretをcustom headerへ束縛し、simple requestとCORSを許可しない。

## 実機評価での明示profile判断

既定Cursor profileのsymlink保存先が利用不能で、本体がENOTDIRで終了することを確認した。通常profileの設定・symlinkは修正しない。親の明示許可により、今回の実IDE評価では `--cursor-profile <existing-directory>` を起動時だけ指定する。これはfallbackではなく通常経路への明示入力であり、APIから変更できない。source rootとの祖先/子孫重複を拒否し、extensions directoryもprofile内へ分離して拡張を無効化する。サインイン・既存設定移行は行わない。

固定executableと固定cli.jsに引数配列で渡す。remote CLIへ誘導する環境変数、Node optionを除去しsystem PATHに限定する。default/isolatedでcore起動経路を併存させない。APIが返すのはprofile種別のみでabsolute pathは返さない。実GUIのfile/lineを親が確認するまでは、子の終了0やprocess存在を位置移動成功の証拠にしない。

macOS実機では長いprofile pathに作るUnix IPC socketがEINVALで失敗した。canonical profile pathは80 bytes以内へ制限し、評価時は短い専用一時directoryを明示指定する。長すぎる入力を別profileへ置き換えない。

## #56 レビュー後の追記

CLIの出力を0.1.1とし、正規契約に `metadata.sourceIndex` を追加した。新しいWebは0.1も明示的に読み込む。許可したプレビューで既に読み取ったバイト列をSHA-256で照合する。照合範囲はそのファイルだけで、不一致なら記録行のずれを警告しCursor起動を止める。指紋がなければ未照合と明示する。graphが権限を付与することはなく、起動前の再読・同一性検査も引き続き行う。リポジトリ全体の同一性や信頼性を判定する仕組みではない。
