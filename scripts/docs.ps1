<#
.SYNOPSIS
  Build the planetsim book (mdBook) and the API reference (rustdoc) into
  one site at target/book/index.html.

.DESCRIPTION
  The book's pages are README.md, DESIGN.md, CHANGELOG.md and docs/*.md;
  docs/SUMMARY.md lists them. Every docs/*.md must be listed there, or this
  fails, so no page is silently left out. rustdoc runs through the build
  queue (`cargo docs`) and its output is copied into the book's api/ folder.

  Needs mdbook: `cargo install mdbook --locked`.

.PARAMETER NoApi
  Skip rustdoc; build only the book.
.PARAMETER Open
  Open the result in the browser.
.PARAMETER Serve
  Serve the book with live reload (mdbook serve) instead of building once.
#>
param([switch]$NoApi, [switch]$Open, [switch]$Serve)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

if (-not (Get-Command mdbook -ErrorAction SilentlyContinue)) {
    throw "mdbook not found. Install it with: cargo install mdbook --locked"
}

# Every page in docs/ must be in SUMMARY.md (one list of pages, checked).
$summary = Get-Content docs/SUMMARY.md -Raw
$listed = [regex]::Matches($summary, '\]\(([^)]+\.md)\)') | ForEach-Object { $_.Groups[1].Value }
$missing = Get-ChildItem docs -Filter *.md | Where-Object {
    $_.Name -ne 'SUMMARY.md' -and $listed -notcontains $_.Name
} | ForEach-Object Name
if ($missing) {
    throw "Not in docs/SUMMARY.md: $($missing -join ', ')"
}

if ($Serve) { mdbook serve --open; exit $LASTEXITCODE }

mdbook build
if ($LASTEXITCODE) { exit $LASTEXITCODE }

if (-not $NoApi) {
    pwsh -File scripts/cargo-queue.ps1 -Brief docs
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $api = Join-Path $root 'target/book/api'
    if (Test-Path $api) { Remove-Item -Recurse -Force $api }
    Copy-Item -Recurse (Join-Path $root 'target/doc') $api

    # rustdoc (stable) writes no front page. Give api/ one listing the
    # crates it documented (read from its folders, so it never goes stale),
    # and point the raw target/doc/ at the book.
    $crates = Get-ChildItem $api -Directory | Where-Object {
        Test-Path (Join-Path $_.FullName 'index.html')
    } | ForEach-Object Name
    $items = ($crates | ForEach-Object { "<li><a href=""$_/index.html"">$_</a></li>" }) -join "`n"
    Set-Content (Join-Path $api 'index.html') @"
<!DOCTYPE html><html><head><meta charset="utf-8"><title>planetsim API</title></head>
<body style="font-family:sans-serif;max-width:40em;margin:2em auto">
<h1>planetsim API reference</h1>
<p><a href="../index.html">&larr; Back to the book (plans, design, status)</a></p>
<ul>
$items
</ul></body></html>
"@
    Set-Content (Join-Path $root 'target/doc/index.html') @"
<!DOCTYPE html><html><head><meta charset="utf-8">
<meta http-equiv="refresh" content="0; url=../book/index.html"><title>planetsim docs</title></head>
<body><a href="../book/index.html">planetsim docs</a></body></html>
"@
}

$index = Join-Path $root 'target/book/index.html'
Write-Host "Book: $index"
if ($Open) { Start-Process $index }
