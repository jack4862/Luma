#requires -Version 7.0
<#
.SYNOPSIS
Luma 依赖漏洞审计一键脚本（离线快照模式）。

.DESCRIPTION
1. 可选先刷新漏洞数据快照（-Refresh，可直连镜像或在离线导入模式下使用本地归档/快照）；
2. 在模拟断网环境（无效代理 + CARGO_NET_OFFLINE）下运行 Python 离线扫描器，仅读取本地快照；
3. 可选调用 cargo-audit.exe 以同一个本地 RustSec 快照做官方工具对拍（--no-fetch --no-yanked --stale --db）；
4. 输出 JSON / Markdown 报告与历史归档，并按退出码执行门禁：
   0=通过；1=工具/参数错误；2=发现达到阈值的漏洞；3=覆盖不完整；4=快照超期。

.EXAMPLE
# 纯离线扫描，报告写入 tools/audit/reports
pwsh -File tools/audit/run_audit.ps1

.EXAMPLE
# 在线（或通过镜像）刷新快照后再扫描
pwsh -File tools/audit/run_audit.ps1 -Refresh

.EXAMPLE
# 离线机导入外部携带的归档/快照后扫描
pwsh -File tools/audit/run_audit.ps1 -Refresh -RustSecArchive C:\audit\advisory-db.tar.gz -NpmImport C:\audit\npm-advisories.json

.EXAMPLE
# 使用 cargo-audit.exe 对拍
pwsh -File tools/audit/run_audit.ps1 -CargoAudit C:\tools\cargo-audit.exe
#>
[CmdletBinding()]
param(
    # 扫描前先刷新漏洞数据快照；不指定本开关时全程不访问网络
    [switch]$Refresh,
    # 仅刷新指定生态的快照（需与 -Refresh 同用）
    [ValidateSet('rust', 'npm')]
    [string]$RefreshOnly,
    # 本地 RustSec advisory-db tar.gz 归档（离线导入，替代网络下载）
    [string]$RustSecArchive,
    # 已有 npm-advisories.json 快照（离线导入，替代 bulk 接口查询）
    [string]$NpmImport,
    # RustSec 快照下载地址（可改为内网镜像）
    [string]$RustSecUrl,
    # npm bulk advisory 接口地址（可改为兼容镜像）
    [string]$NpmBulkUrl,
    # cargo-audit.exe 路径；未指定时依次查找环境变量 CARGO_AUDIT、tools/audit/bin、PATH、~/.cargo/bin
    [string]$CargoAudit,
    # 跳过 cargo-audit 对拍（仅使用 Python 离线扫描器）
    [switch]$SkipCargoAudit,
    # 报告输出目录（默认 tools/audit/reports）
    [string]$ReportDir,
    # 阻断阈值：达到该级别的漏洞使门禁失败（unknown 严重度按 moderate 保守处理）
    [ValidateSet('none', 'low', 'moderate', 'high', 'critical')]
    [string]$FailOn = 'low',
    # 快照最大允许年龄（天），超期退出码 4；0 表示不检查
    [int]$MaxSnapshotAgeDays = 14,
    # 关闭 npm 快照覆盖完整性门禁（默认启用：lock 不一致/覆盖缺口/未解析范围时退出码 3）
    [switch]$NoStrictCoverage,
    # 不写入 history 历史归档
    [switch]$NoHistory
)

$ErrorActionPreference = 'Stop'

$AuditDir = $PSScriptRoot
$Root = (Resolve-Path (Join-Path $AuditDir '..\..')).Path
$Cache = Join-Path $AuditDir 'cache'
if (-not $ReportDir) { $ReportDir = Join-Path $AuditDir 'reports' }
$ReportDir = [System.IO.Path]::GetFullPath($ReportDir)

$AuditScript = Join-Path $AuditDir 'offline_audit.py'
$RefreshScript = Join-Path $AuditDir 'refresh_snapshots.py'
$JsonOut = Join-Path $ReportDir 'latest.json'
$MdOut = Join-Path $ReportDir 'latest.md'
$CaJson = Join-Path $ReportDir 'cargo-audit.json'
$CaErr = Join-Path $ReportDir 'cargo-audit.stderr.txt'

function Write-Info([string]$Message) { Write-Host "[run-audit] $Message" }

# ── 0. 基础检查 ──
$pythonCmd = Get-Command python -ErrorAction SilentlyContinue
if (-not $pythonCmd) {
    Write-Error '[run-audit] 未找到 python（需要 Python 3.11+ 以支持 tomllib）'
    exit 1
}
$pythonExe = $pythonCmd.Source
$env:PYTHONIOENCODING = 'utf-8'
New-Item -ItemType Directory -Force -Path $ReportDir | Out-Null

# ── 1. 可选刷新快照（此阶段允许网络，默认走官方源，可用镜像/离线归档参数替换） ──
if ($Refresh) {
    $refreshArgs = @($RefreshScript, '--repo', $Root, '--cache', $Cache)
    if ($RefreshOnly) { $refreshArgs += @('--only', $RefreshOnly) }
    if ($RustSecArchive) { $refreshArgs += @('--rustsec-archive', $RustSecArchive) }
    if ($NpmImport) { $refreshArgs += @('--npm-import', $NpmImport) }
    if ($RustSecUrl) { $refreshArgs += @('--rustsec-url', $RustSecUrl) }
    if ($NpmBulkUrl) { $refreshArgs += @('--npm-bulk-url', $NpmBulkUrl) }
    Write-Info "刷新快照：$RefreshScript"
    & $pythonExe @refreshArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[run-audit] 快照刷新失败（退出码 $LASTEXITCODE）；旧快照未被破坏。若需继续使用旧快照，请去掉 -Refresh 重新执行。" -ForegroundColor Red
        exit 1
    }
}

$RustDb = Join-Path $Cache 'rustsec-advisory-db'
$NpmSnap = Join-Path $Cache 'npm-advisories.json'
if (-not (Test-Path $RustDb) -or -not (Test-Path $NpmSnap)) {
    Write-Host "[run-audit] 找不到离线快照：请先执行 -Refresh，或将快照目录放入 $Cache（需包含 rustsec-advisory-db/ 与 npm-advisories.json）。" -ForegroundColor Red
    exit 1
}

# ── 2. 模拟无公网直连环境：设置无效代理并禁止 Cargo 联网 ──
$proxyVars = @('HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY', 'NO_PROXY', 'CARGO_NET_OFFLINE')
$savedEnv = @{}
foreach ($name in $proxyVars) { $savedEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
$env:HTTP_PROXY = 'http://127.0.0.1:9'
$env:HTTPS_PROXY = 'http://127.0.0.1:9'
$env:ALL_PROXY = 'http://127.0.0.1:9'
$env:NO_PROXY = ''
$env:CARGO_NET_OFFLINE = 'true'

$auditExit = 1
$mismatch = $false
$caExit = $null
$caVulns = $null
$caWarnings = $null
$caExeUsed = $null
try {
    # ── 3. Python 离线扫描器（无任何网络访问代码） ──
    $auditArgs = @(
        $AuditScript, '--repo', $Root, '--cache', $Cache,
        '--json', $JsonOut, '--markdown', $MdOut,
        '--fail-on', $FailOn, '--max-snapshot-age-days', $MaxSnapshotAgeDays
    )
    if (-not $NoStrictCoverage) { $auditArgs += '--strict-coverage' }
    Write-Info '离线扫描（模拟断网：HTTP(S)_PROXY=127.0.0.1:9，CARGO_NET_OFFLINE=true）'
    & $pythonExe @auditArgs
    $auditExit = $LASTEXITCODE
    Write-Info "Python 离线扫描退出码：$auditExit"

    # ── 4. cargo-audit 官方工具对拍（使用同一份本地 RustSec 快照） ──
    if (-not $SkipCargoAudit) {
        $candidates = @()
        if ($CargoAudit) { $candidates += $CargoAudit }
        if ($env:CARGO_AUDIT) { $candidates += $env:CARGO_AUDIT }
        $candidates += (Join-Path $AuditDir 'bin\cargo-audit.exe')
        $cmdFound = Get-Command 'cargo-audit.exe' -ErrorAction SilentlyContinue
        if ($cmdFound) { $candidates += $cmdFound.Source }
        if ($env:USERPROFILE) { $candidates += (Join-Path $env:USERPROFILE '.cargo\bin\cargo-audit.exe') }
        foreach ($c in $candidates) {
            if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) { $caExeUsed = (Resolve-Path -LiteralPath $c).Path; break }
        }
        if (-not $caExeUsed) {
            Write-Info '未找到 cargo-audit.exe，跳过官方工具对拍（不影响离线扫描结论；可通过 -CargoAudit 或环境变量 CARGO_AUDIT 指定）'
        } else {
            Write-Info "cargo-audit 对拍：$caExeUsed"
            if (Test-Path $CaJson) { Remove-Item $CaJson -Force }
            if (Test-Path $CaErr) { Remove-Item $CaErr -Force }
            & $caExeUsed audit --no-fetch --no-yanked --stale --db $RustDb --file (Join-Path $Root 'Cargo.lock') --format json 2> $CaErr | Set-Content -Path $CaJson -Encoding utf8
            $caExit = $LASTEXITCODE
            $caReport = $null
            if ((Test-Path $CaJson) -and ((Get-Item $CaJson).Length -gt 0)) {
                try { $caReport = Get-Content $CaJson -Raw -Encoding utf8 | ConvertFrom-Json } catch {
                    Write-Host "[run-audit] 警告：cargo-audit 输出无法解析为 JSON：$($_.Exception.Message)" -ForegroundColor Yellow
                }
            }
            if ($caReport) {
                $caVulns = [int]$caReport.vulnerabilities.count
                $caWarnings = 0
                if ($caReport.warnings) {
                    foreach ($prop in $caReport.warnings.PSObject.Properties) { $caWarnings += @($prop.Value).Count }
                }
                $pySummary = $null
                if (Test-Path $JsonOut) { $pySummary = (Get-Content $JsonOut -Raw -Encoding utf8 | ConvertFrom-Json) }
                Write-Info "cargo-audit 结果：exit=$caExit vulnerabilities=$caVulns warnings=$caWarnings"
                if ($caExit -ne 0 -and $caExit -ne 1) {
                    Write-Host "[run-audit] 警告：cargo-audit 异常退出码 $caExit（详见 $CaErr）" -ForegroundColor Yellow
                }
                if ($caVulns -gt 0 -and $auditExit -ne 2) {
                    $mismatch = $true
                    Write-Host "[run-audit] 不一致：cargo-audit 检出 $caVulns 个漏洞，但 Python 离线扫描未阻断，按更严格结论判定失败。" -ForegroundColor Red
                } elseif ($pySummary -and $caVulns -eq [int]$pySummary.summary.total) {
                    Write-Info "对拍一致：cargo-audit 与 Python 离线扫描均报告 $caVulns 个漏洞"
                } elseif ($pySummary) {
                    Write-Host "[run-audit] 提示：cargo-audit 报告 $caVulns 个漏洞，Python 离线扫描报告 $($pySummary.summary.total) 个，请核对 $JsonOut 与 $CaJson。" -ForegroundColor Yellow
                }
            } else {
                Write-Host "[run-audit] 警告：cargo-audit 未产生有效 JSON（exit=$caExit，详见 $CaErr），继续以 Python 离线扫描结论为准。" -ForegroundColor Yellow
            }
        }
    } else {
        Write-Info '已按参数跳过 cargo-audit 对拍'
    }
} finally {
    foreach ($name in $proxyVars) {
        if ($null -eq $savedEnv[$name]) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
        else { Set-Item "Env:$name" $savedEnv[$name] }
    }
}

# ── 5. 历史归档（最多保留 30 份） ──
if (-not $NoHistory) {
    $histDir = Join-Path $ReportDir 'history'
    New-Item -ItemType Directory -Force -Path $histDir | Out-Null
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    if (Test-Path $JsonOut) { Copy-Item $JsonOut (Join-Path $histDir "audit-$stamp.json") -Force }
    if (Test-Path $MdOut) { Copy-Item $MdOut (Join-Path $histDir "audit-$stamp.md") -Force }
    if (Test-Path $CaJson) { Copy-Item $CaJson (Join-Path $histDir "cargo-audit-$stamp.json") -Force }
    foreach ($pattern in @('audit-*.json', 'audit-*.md', 'cargo-audit-*.json')) {
        Get-ChildItem $histDir -Filter $pattern -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending | Select-Object -Skip 30 |
            Remove-Item -Force -ErrorAction SilentlyContinue
    }
    Write-Info "历史归档目录：$histDir"
}

# ── 6. 最终门禁结论 ──
$finalExit = $auditExit
if ($mismatch -and $finalExit -ne 2) { $finalExit = 2 }
$verdict = switch ($finalExit) {
    0 { '通过' }
    2 { '未通过：发现达到阻断阈值的依赖漏洞' }
    3 { '未通过：npm 快照覆盖不完整（需刷新/导入快照）' }
    4 { '未通过：漏洞快照超期（需刷新快照）' }
    default { '未通过：审计工具执行异常' }
}
Write-Info "门禁结论：$verdict（退出码 $finalExit）"
Write-Info "报告：$MdOut"
Write-Info "报告（JSON）：$JsonOut"
if ($caExeUsed) { Write-Info "cargo-audit 对拍结果：$CaJson" }
exit $finalExit
