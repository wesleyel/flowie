; Flowie's per-user Windows installer. Built by `cargo xtask package --platform windows-x64`, which passes:
;   AppVersion      release version, e.g. 1.3.0-rc.1
;   FileVersion     numeric version for the Setup file's properties, e.g. 1.3.0
;   StageDir        folder with Flowie.exe and LICENSE
; Keep this file UTF-8 with a BOM: the compiler reads it as the system code page otherwise.

#ifndef AppVersion
  #error "Build this with `cargo xtask package --platform windows-x64`"
#endif

[Setup]
; Never change AppId: Windows and winget use it to recognize an installed Flowie.
AppId={{69D14BEE-EAFF-4FE4-B125-071922C2D90F}
AppName=Flowie
AppVersion={#AppVersion}
AppPublisher=Flowie
AppPublisherURL=https://flowie.org/
AppSupportURL=https://github.com/wesleyel/flowie/issues
VersionInfoVersion={#FileVersion}
; Per-user, so neither installing nor updating asks for an administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Flowie
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Held by a running Flowie (flowie_ui::platform::desktop::hold_running_mutex). Setup and the uninstaller
; ask to quit Flowie first instead of closing it over unsaved edits.
AppMutex=FlowieRunning
; `Flowie.exe mcp` helpers started by AI clients don't hold the mutex but do lock the file.
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
SetupIconFile=..\AppIcon.ico
UninstallDisplayIcon={app}\Flowie.exe
UninstallDisplayName=Flowie
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
; Inno Setup 6 doesn't ship Simplified Chinese, so the texts this installer shows are translated below.
Name: "zh"; MessagesFile: "compiler:Default.isl"

[LangOptions]
zh.LanguageName=简体中文
zh.LanguageID=$0804

[Messages]
zh.SetupAppTitle=安装
zh.SetupWindowTitle=安装 %1
zh.UninstallAppTitle=卸载
zh.UninstallAppFullTitle=卸载 %1
zh.InformationTitle=提示
zh.ConfirmTitle=确认
zh.ErrorTitle=错误
zh.SetupAppRunningError=%1 正在运行。%n%n请先退出 %1，再点「确定」继续，或点「取消」退出安装。
zh.UninstallAppRunningError=%1 正在运行。%n%n请先退出 %1，再点「确定」继续，或点「取消」退出卸载。
zh.ExitSetupTitle=退出安装
zh.ExitSetupMessage=安装尚未完成，现在退出将不会安装 Flowie。%n%n要退出吗？
zh.ButtonBack=< 上一步(&B)
zh.ButtonNext=下一步(&N) >
zh.ButtonInstall=安装(&I)
zh.ButtonOK=确定
zh.ButtonCancel=取消
zh.ButtonYes=是(&Y)
zh.ButtonNo=否(&N)
zh.ButtonFinish=完成(&F)
zh.ButtonBrowse=浏览(&B)...
zh.ButtonWizardBrowse=浏览(&R)...
zh.ButtonNewFolder=新建文件夹(&M)
zh.ClickNext=点「下一步」继续，或点「取消」退出安装。
zh.BrowseDialogTitle=选择文件夹
zh.BrowseDialogLabel=在下面选择一个文件夹，然后点「确定」。
zh.WizardSelectDir=选择安装位置
zh.SelectDirDesc=要把 [name] 安装到哪里？
zh.SelectDirLabel3=[name] 将安装到以下文件夹。
zh.SelectDirBrowseLabel=点「下一步」继续。要换一个文件夹，请点「浏览」。
zh.DiskSpaceMBLabel=至少需要 [mb] MB 可用空间。
zh.DirExistsTitle=文件夹已存在
zh.DirExists=文件夹%n%n%1%n%n已存在，仍要安装到这里吗？
zh.WizardSelectTasks=选择附加任务
zh.SelectTasksDesc=还要执行哪些任务？
zh.SelectTasksLabel2=选择安装 [name] 时要执行的附加任务，然后点「下一步」。
zh.WizardReady=准备安装
zh.ReadyLabel1=已准备好在这台电脑上安装 [name]。
zh.ReadyLabel2a=点「安装」开始安装，或点「上一步」修改设置。
zh.ReadyLabel2b=点「安装」开始安装。
zh.ReadyMemoDir=安装位置：
zh.ReadyMemoTasks=附加任务：
zh.WizardPreparing=正在准备安装
zh.PreparingDesc=正在准备在这台电脑上安装 [name]。
zh.CannotContinue=安装无法继续，请点「取消」退出。
zh.ApplicationsFound=以下程序正在使用需要更新的文件，建议允许安装程序自动关闭它们。
zh.CloseApplications=自动关闭这些程序(&A)
zh.DontCloseApplications=不关闭这些程序(&D)
zh.WizardInstalling=正在安装
zh.InstallingLabel=正在安装 [name]，请稍候。
zh.FinishedHeadingLabel=[name] 安装完成
zh.FinishedLabelNoIcons=[name] 已安装到这台电脑。
zh.FinishedLabel=[name] 已安装到这台电脑，可从开始菜单打开。
zh.ClickFinish=点「完成」退出安装。
zh.ConfirmUninstall=确定要卸载 %1 吗？你的大纲会保留在这台电脑上。
zh.UninstallStatusLabel=正在卸载 %1，请稍候。
zh.UninstalledAll=%1 已从这台电脑卸载。
zh.UninstalledMost=%1 已卸载。%n%n有些文件未能删除，可以手动删除。
zh.WizardUninstalling=卸载进度
zh.StatusUninstalling=正在卸载 %1...
en.ConfirmUninstall=Uninstall %1? Your outline stays on this computer.

[CustomMessages]
en.PackageType=Flowie share package
zh.PackageType=Flowie 分享包
zh.AdditionalIcons=附加快捷方式：
zh.CreateDesktopIcon=创建桌面快捷方式(&D)
zh.LaunchProgram=打开 %1

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\Flowie.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Flowie"; Filename: "{app}\Flowie.exe"
Name: "{autodesktop}\Flowie"; Filename: "{app}\Flowie.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.flowie"; ValueType: string; ValueData: "Flowie.Package"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\Flowie.Package"; ValueType: string; ValueData: "{cm:PackageType}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Flowie.Package\DefaultIcon"; ValueType: string; ValueData: "{app}\Flowie.exe,0"
Root: HKA; Subkey: "Software\Classes\Flowie.Package\shell\open\command"; ValueType: string; ValueData: """{app}\Flowie.exe"" ""%1"""

[Run]
Filename: "{app}\Flowie.exe"; Description: "{cm:LaunchProgram,Flowie}"; Flags: nowait postinstall skipifsilent
