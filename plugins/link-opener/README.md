# 链接打开

在综合搜索中粘贴 `https://`、`http://`、`mailto:` 或 `tel:` 链接。等「打开链接」候选出现后按回车，即可用系统关联的应用打开。右键选择「复制链接」可复制候选显示的地址。

- 输入 `link example.com` 可补全为 HTTPS 地址。综合搜索中的裸域名沿用普通搜索行为。
- 在插件设置的「允许的应用链接协议」中每行新增一个协议名，例如 `vscode`、`steam` 或 `ms-settings`。之后可输入 `link vscode://…` 或 `link ms-settings:display`。Windows 需要已注册相应的处理程序。
- 本地文件路径和 `file://` 交给路径打开插件。链接打开每次处理一条链接，并在候选中展示实际打开的地址。

可在设置的插件管理页安装 `link-opener-windows-x64.zip`。从源码构建时，在仓库根目录运行 `./dev.ps1 build -Release -Bin link-opener`，将 `target/release/link-opener.exe` 与本目录的 `plugin.json`、`settings.default.toml`、`settings.schema.json` 放入同一个 `link-opener` 文件夹，再用插件管理页安装该文件夹。
