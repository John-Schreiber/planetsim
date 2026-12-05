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
}

$index = Join-Path $root 'target/book/index.html'
Write-Host "Book: $index"
if ($Open) { Start-Process $index }
