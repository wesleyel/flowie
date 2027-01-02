<!-- Outline MD——条目以 […] 标签块结尾，见 crates/outlinemd/SPEC.md；快捷键与 day: 占位符在插入时填入，模板变量保留原样。 -->
- Flowie 教程——从这里开始  [id:tutorial, star]
  从「文件 → 新建页面」或大纲旁的加号开始写。临时想法可用「文件 → 快捷录入」。在「文件 → 启动时」选择恢复上次页面、首页、今日日记或当前页。
  四部分结构：「快速上手」五分钟掌握核心操作；「动手实验场」把常用与最新功能做成可交互示例；「实战场景示例」可直接点圆点进入改成自己的页面；「参考与完整文档」独立列出速查与官网手册链接。带箭头的条目是折叠的（按 {{key:expand}} 展开）。学完后删掉这一页即可，「帮助 → Flowie 教程」可随时找回。
  - # 快速上手
    - [ ] 点击这一行末尾按 Enter 新建条目；Tab 缩进，Shift-Tab 取消缩进
    - [ ] 按 {{key:note}} 在条目下写备注（Shift-Enter 换行，再按 {{key:note}} 回到条目）
      就像这条备注。备注适合放长段文字；在末尾空行再按一次 Enter 会新建下一条。
    - [ ] 按 {{key:complete}} 勾选待办；按 {{key:collapse}} / {{key:expand}} 折叠或展开（{{key:level-1}}–{{key:level-3}} 按层级折叠整页）
      在「大纲」菜单里选「整页多展开一层」，每个折叠处只打开下一层；选「整页少展开一层」，只收起最深的一层。页面前两层的条目展开时，右侧显示下面的待办进度；折叠时显示子条目数量，点数字即可展开。
    - [ ] 点击条目圆点（或按 {{key:zoom-in}}）进入它——每个条目都是一页；按 {{key:zoom-out}} 或点顶部路径返回  [id:zoom]
    - [ ] 在条目开头输入 /（中文输入法下按 、 也可）插入标题、待办、公式、内联搜索和模板；按 {{key:jump}} 跳转或新建页面，{{key:find}} 搜索，{{key:command-palette}} 打开命令面板
    - 所有内容自动保存在本机；任何操作都能用 {{key:undo}} 撤销（{{key:today}} 打开今日日记，{{key:sidebar}} 开关大纲侧栏，点侧栏的「收藏」或「大纲」可收起该分组，「大纲」旁的按钮可一键全部展开或折叠）
  - # 动手实验场
    下面的每个实验都可以直接点击、编辑、勾选或折叠来试手感。
    - ## 实验 1：实时内联搜索（/query）
      - 在任意条目中输入 /query 即可原地嵌入实时搜索结果。点击下方查询胶囊可修改条件（试试改成 #示例），直接在结果卡片里勾选待办，结果超过 20 条时还可在卡片底部翻页：
      - {{query is:todo is:open}}
      - 几条用来试筛选、标签和勾选的练习待办：
        - [ ] 补货咖啡豆 #示例 @小林 {{day:today}}
        - [ ] 核对发布清单 #示例
      - 提示：点击侧栏的「搜索与跳转」（或按 {{key:jump}}），输入关键词后点星标即可收藏搜索词——它会出现在侧栏「收藏」下（已预先保存 `is:todo is:open`），点击即可随时重新执行全库搜索。
    - ## 实验 2：可复用模板（/）
      - 把任意条目及子项保存为模板：右键下面的「每日站会模板」→「保存为模板」，之后在任意空行输入 / 即可插入全新副本并自动展开日期时间变量
      - 输入 /templates（或「大纲 → 管理模板…」）可跳转源模板、设置自定义名称与 /缩写（如 /standup），或搜索 `is:template` 列出所有模板
      - 每日站会模板——右键我选择「保存为模板」  [collapsed]
        - {{date}}（{{weekday}}）· 开始 {{time}} · 记录 {{datetime}} · 下次复盘 {{tomorrow}}
        - 昨日进展
        - 今日重点
          备注：保持简短、可执行。
        - 阻塞问题 #standup
    - ## 实验 3：双向链接、反向链接与实时镜像  [collapsed]
      - 在非编辑状态下点击 [快速上手：进入页面](flowie:@zoom) 可直接跳转——页面底部会在「反向链接」里列出这一条
      - 在桌面端打开 flowie://node/ 链接可直达条目。加上 ?expand=all 可临时展开整个分支，?expand=none 只显示直接子项。原来的折叠状态会保留。
      - 输入 `[[`（中文输入法下 `【【` 也可）链接到任意条目
        - 编辑时，链接、#标签、@提及 和日期都能像普通文字一样直接改。点一下链接，下方会显示它的网址；点一下日期会打开日历。点网址或按 F2 修改网址，按住 {{mod:alt}} 点击会选中整个链接
        - 光标放在 #标签 或 @提及 里按 F2，所有用到它的地方（含 #父/子 子标签）都会一起改名
        - 用 `/` 组织层级标签（如 #项目/设计）：搜索或点击 #项目 会一并匹配其下所有子标签
      - 实时镜像（/mirror）让同一个条目出现在多个地方——试着修改下面任意一条：
        - 我是原件——编辑我，下面的副本会实时同步  [id:mirror]
        -  [mirror:mirror]
    - ## 实验 4：富文本、数学公式、块类型与图片  [collapsed]
      - 把光标放进带样式的文字，两边会显示符号，离开后收起：**加粗**（{{key:bold}}）、*斜体*（{{key:italic}}）、~~删除线~~（{{key:strikethrough}}）、`行内代码`（{{key:code}}）、==高亮==（{{key:highlight}}），以及 {red}红{/} {orange}橙{/} {yellow}黄{/} {green}绿{/} {blue}蓝{/} {purple}紫{/} {gray}灰{/}
      - 先按格式快捷键再打字，接下来的文字就带上这种样式，再按一次停止；光标底部出现小横脚，表示接着打的字会沿用旁边的样式
      - 按 {{key:format-bar}} 打开格式条，再按 1–7 选文字颜色、0 去掉颜色、⌫ 清除格式、回车沿用上次的颜色
      - 原生 LaTeX 公式：把光标放进 $e^{i\pi}+1=0$，就能在原处改源码，结果浮在下方，按 Esc 收起。输入 `$x^2$` 写句中公式，输入 `$$` 写独立公式，也可以按 {{key:math}}。公式里按 Tab 在括号间跳转，按回车换行，右键可拷贝（`\$` 和 `$5` 这样的价格保持普通文字）：
        - $$\int_0^1 x^2\,dx = \frac{1}{3}$$
      - 块类型（在条目开头输入 / 切换）：
        - 不带圆点的纯正文段落  [kind:paragraph]
        1. 编号列表第一条
        2. 会自动延续编号的第二条
        - > 引用块——按 Shift-Enter 在引用内换行
        - fn main() { println!("Hello, Flowie!"); }  [kind:code]
      - 图片：粘贴或拖入图片到条目上，或输入 /image；选中下面的图标按空格看大图，右键可编辑：
        - Flowie 的图标  [image:icon]
  - # 实战场景示例
    点击任意示例左侧的圆点即可进入，直接改成你自己的页面。
    - 项目中枢：网站改版上线  [collapsed, id:project]
      目标：本月上线新首页。任务、动态查询与会议记录集中在一页。
      - ## 任务
        - [x] 确定字体与配色令牌 #上线
        - [ ] 首页重做与上线 @小林 {{day:tomorrow}}  [id:task]
          - [ ] 头图与标语
          - [ ] 移动端适配
        - [ ] 接入数据统计 #上线
      - ## 实时 #上线 任务汇总
        - {{query #上线}}
      - ## 会议记录
        - {{day:today}} 周会——进度直接关联 [首页重做与上线](flowie:@task)；==周五前定稿文案==
    - 读书笔记：《原则》  [collapsed]
      作者：瑞·达利欧。章节作条目，摘录与思考逐层缩进。
      - ## 摘录
        - > 痛苦 + 反思 = 进步
        - > 把你的目标和欲望区分开
      - ## 我的思考
        - 每次失误后写一条复盘 #想法
          可以用 /mirror 把行动项同步放进 [网站改版上线](flowie:@project)，两边修改实时一致。
  - # 参考与完整文档
    - ## 常用速查  [collapsed]
      - 导航与专注：{{key:page-back}} / {{key:page-forward}} 历史后退/前进，{{key:home-page}} 回主页，{{key:scroll-top}} / {{key:scroll-bottom}} 滚到顶部/末尾，{{key:typewriter-mode}} 打字机模式，{{key:reading-mode}} 阅读模式
      - 编辑与整理：{{key:move-up}} / {{key:move-down}} 上下移动条目，Esc 后 Shift-↑/↓ 多选，{{key:move-to}} 移动到页面，{{key:duplicate}} 复制子树，{{key:copy-plain}} 复制纯文本，{{key:redo}} 重做，{{key:delete-bullet}} 移入废纸篓（保留 30 天）
      - 编辑时，用 {{key:outline-text-increase}}、{{key:outline-text-decrease}}、{{key:outline-text-reset}} 调整大纲字号。在「设置 → 外观 → 大纲字号」下可查看当前快捷键。
      - 在 Windows 和 Linux 客户端，点一下条目正文，按住 {{mod:ctrl}} 在大纲上滚动鼠标滚轮，看看文字和圆点如何一起变大或变小。
      - 快捷录入、主题与设置：桌面端任意位置按 {{global-capture}} 呼出快捷录入；{{key:toggle-theme}} 切换浅色/深色模式；{{key:settings}} 打开设置（语言、主题、字体、侧栏插画、栏宽、快捷键、同步与 MCP）
      - 桌面端直接下载安装的用户可在「设置 → 关于」选择 RC 候选版（同时接收正式版）或实验性 Nightly；关闭两个预览开关时仅接收正式版。从 RC 切回正式版不会降级，Nightly 与其他渠道间切换需备份并手动安装兼容版本。Homebrew 和 App Store 安装的版本使用各自的更新渠道。
      - 窄屏下可通过设置顶部的分类选择器切换；搜索设置时，用 ↑ / ↓ 浏览匹配项，回车打开。
      - 搜索过滤条件："精确短语"、-排除、#标签、@人名、is:todo、is:open、is:done、is:heading、is:quote、is:code、is:template、has:note、has:image、is:new、changed:7d、date:today、before:2026-12-31、after:today
      - 模板动态变量：`{{date}}` / `{{today}}`、`{{tomorrow}}`、`{{time}}`、`{{datetime}}`、`{{weekday}}`
    - ## 官网完整文档（flowie.org）
      - [文档总览](https://flowie.org/zh-cn/docs/) —— 完整目录与全站全文检索
      - [编辑、搜索与数据管理](https://flowie.org/zh-cn/guide/usage/) —— 标记语法、数学公式、搜索、OPML / Markdown / .flowie 导入导出与本地存储路径
      - [快捷键与语法速查表](https://flowie.org/zh-cn/guide/cheatsheet/) —— 全平台快捷键、/ 斜杠命令与搜索过滤算子
      - [多端同步与 Docker 自建](https://flowie.org/zh-cn/guide/sync/) —— iCloud 同步与自建 Docker flowie-server
      - [连接 AI 助手 (MCP)](https://flowie.org/zh-cn/guide/mcp/) —— 接入 Claude Code、Claude Desktop 或 Cursor，支持单步撤销、读取大纲图片，以及在「设置 → Agent」中填写自定义指令
        - 让助手用 read 查找条目并附上直达链接。把多处修改合并到一次 write 中，就能一步撤销。
