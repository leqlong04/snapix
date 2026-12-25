# Test + build release. Co Rust portable o D:\code\.rust thi dung, khong thi dung cargo trong PATH
if (Test-Path 'D:\code\.rust\cargo\bin\cargo.exe') {
    $env:RUSTUP_HOME = 'D:\code\.rust\rustup'
    $env:CARGO_HOME = 'D:\code\.rust\cargo'
    $env:PATH = "D:\code\.rust\cargo\bin;$env:PATH"
}
Push-Location $PSScriptRoot
New-Item -ItemType Directory target -Force | Out-Null
$rel = Start-Process cargo 'build --release --target-dir target\rel' -NoNewWindow -PassThru -RedirectStandardError target\rel.log
$null = $rel.Handle
cmd /c "cargo test 2>&1"
$testCode = $LASTEXITCODE
cmd /c "cargo test -- --ignored 2>&1"
$testCode += $LASTEXITCODE
$rel.WaitForExit()
Get-Content target\rel.log
if ($testCode -eq 0 -and $rel.ExitCode -eq 0) {
    # App dang chay thi khong ghi de duoc nhung doi ten duoc
    Remove-Item snapix.old.exe -Force -ErrorAction SilentlyContinue
    if (Test-Path snapix.exe) { Move-Item snapix.exe snapix.old.exe -Force }
    Copy-Item target\rel\release\snapix.exe . -Force
    Remove-Item snapix.old.exe -Force -ErrorAction SilentlyContinue
    '{0:N0} KB  snapix.exe' -f ((Get-Item snapix.exe).Length / 1KB)
} else { "LOI: test=$testCode release=$($rel.ExitCode)" }
Pop-Location
