#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if ($env:TWITCH_CLIENT_ID -and $env:TWITCH_CLIENT_ID -cnotmatch '^[A-Za-z0-9]{10,80}$') {
        throw 'Invalid public TWITCH_CLIENT_ID'
    }
    if (!(Test-Path -LiteralPath 'Cargo.lock')) {
        cargo generate-lockfile
        if ($LASTEXITCODE) { throw 'Cannot resolve Cargo dependencies' }
    }
    cargo test --locked --all-features
    if ($LASTEXITCODE) { throw 'Rust tests failed' }
    $out = 'dist/rust'
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    # Include the dependency inventory and the license files supplied by the
    # exact Windows crates used for these packages. Never bundle local paths.
    $raw = cargo metadata --locked --format-version 1 --all-features --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'Cannot read Rust dependency metadata' }
    $manifest = ($raw -join "`n") | ConvertFrom-Json -AsHashtable -Depth 100
    $notices = foreach ($package in ($manifest.packages | Sort-Object name, version)) {
        if (!$package.source) { continue }
        "$($package.name) $($package.version)    $($package.license)"
        "https://crates.io/crates/$($package.name)/$($package.version)"
        $crateDir = Split-Path -Parent $package.manifest_path
        foreach ($file in (Get-ChildItem -LiteralPath $crateDir -File | Sort-Object Name)) {
            if ($file.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)([-._].*)?$') {
                Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8
            }
        }
        ''
    }
    Set-Content -LiteralPath "$out/RUST-NOTICES.txt" -Value $notices -Encoding utf8
    $tree = cargo tree --locked --target x86_64-pc-windows-msvc -e normal --prefix none
    if ($LASTEXITCODE) { throw 'Cannot inspect native dependencies' }
    if ($tree -match '^(wry|webview2-com|tauri|axum|webkit2gtk|cef|electron) v') {
        throw 'Unexpected web UI runtime in native build'
    }
    cargo build --locked --release
    if ($LASTEXITCODE) { throw 'Cannot build native client' }
    $name = "HotS-Twitch-Companion-Native-x64"
    $exe = "$out/$name.exe"
    Copy-Item -LiteralPath target/release/companion.exe -Destination $exe -Force
    & "$PSScriptRoot/smoke.ps1" -Executable $exe
    $archive = "$out/$name.zip"
    Compress-Archive -LiteralPath $exe, 'LICENSE', 'THIRD_PARTY_NOTICES.txt', "$out/RUST-NOTICES.txt", 'rust/README.ru.md', 'Cargo.lock' -DestinationPath $archive -Force
    $sums = foreach ($item in @($exe, $archive)) {
        $hash = (Get-FileHash -LiteralPath $item -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $(Split-Path -Leaf $item)"
    }
    Set-Content -LiteralPath "$out/SHA256SUMS.txt" -Value $sums -Encoding ascii
} finally {
    Pop-Location
}
