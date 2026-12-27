# Opens the real program on a Windows desktop, drives it with remote-style keys, and
# saves screenshots to shots/. Fails if a window dies or the page misses the input.
. $PSScriptRoot\ui.ps1
# This computer has Visual C++'s runtime library, but a fresh Windows does not: couch.exe must not need it.
if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match '(?i)(vcruntime|msvcp)\d+(_\d)?\.dll') { throw "couch.exe needs $($Matches[0])" }
$env:COUCH_DATA = "$root\shots\data"

$p = Open launcher @('--demo')
Shot 1-home
Key $right, $right, $ok; Shot 2-game
Key $back, $back, $right, $down, $down; Shot 3-library
if ($p.HasExited) { Get-Content shots\launcher.err; throw 'the launcher died' }
Stop-Process $p

$web = Start-Process python @('ci/serve.py', 'ci/site') -PassThru -RedirectStandardOutput shots\page.log -RedirectStandardError shots\page.err
Start-Sleep 1
$env:RUST_LOG = 'warn,gilrs=error,couch=debug'
$p = Open browser @('--browser', 'http://127.0.0.1:8899/')
# The first start of WebView2 can be slow, so wait for the page itself.
foreach ($n in 1..60) { if ((Get-Content shots\browser.err -Raw) -match 'done: true, url: "http') { break }; Start-Sleep 1 }
Write-Host "page loaded after about $n more seconds"
Start-Sleep 1
Shot 4-browser
Key $up, $up, $up, $up, $up, $down, $ok; Start-Sleep 1; Shot 5-keyboard
Key $ok, $right, $ok; Shot 6-typed
Key $back; Key $ok 900; Shot 7-menu
Key $left, $ok; Start-Sleep 2
$closed = $p.HasExited
if (!$closed) { Shot 8-not-closed; Stop-Process $p }

# A web app with TV keys, showing protected video.
$p = Open app @('--browser', 'http://127.0.0.1:8899/drm.html', '--app', 'Movie', '--controls', 'keys')
foreach ($n in 1..90) { if ((Get-Content shots\page.log -Raw) -match 'protected video plays|widevine false|load failed') { break }; Start-Sleep 1 }
Write-Host "protected video answered after $n seconds"
Key $right; Shot 9-app
Key $ok 900; Shot 10-app-menu
Key $left, $ok; Start-Sleep 2
$appClosed = $p.HasExited
if (!$appClosed) { Shot 11-app-not-closed; Stop-Process $p }
Stop-Process $web
$log = Get-Content shots\page.log -Raw
Write-Host $log
Get-Content shots\browser.err
if ($log -notmatch 'click box trusted=true') { throw 'the text box was not clicked' }
if ($log -notmatch 'input qw') { throw 'the on-screen keyboard did not type' }
if (!$closed) { throw 'the menu did not close the browser' }
if ($log -notmatch 'key ArrowRight trusted=true') { throw 'the app did not get the arrow key' }
if (!$appClosed) { throw 'the menu did not close the app' }
if ($log -notmatch 'protected video plays, encrypted=true') { throw 'protected video did not play' }
