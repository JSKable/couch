# Installs a test game and a test app the way the Microsoft Store does (as packages), plus a Start
# menu shortcut to a loose program. Then checks, with remote-style keys only, that Couch finds and
# starts all three.
. $PSScriptRoot\ui.ps1
$env:COUCH_DATA = "$root\shots\store-data"
$work = "$root\shots\store-work"
New-Item -ItemType Directory -Force $work | Out-Null
Set-ItemProperty (New-Item -Force HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock).PSPath AllowDevelopmentWithoutDevLicense 1 -Type DWord

# A program that only notes that it ran, and where.
Set-Content "$work\prog.cs" @'
class P { static void Main() {
  var me = System.Reflection.Assembly.GetExecutingAssembly().Location;
  System.IO.File.WriteAllText(System.IO.Path.Combine(System.IO.Path.GetTempPath(), "couch-ran-" + System.IO.Path.GetFileNameWithoutExtension(me)), System.Environment.CurrentDirectory);
} }
'@
function Program($file) {
  & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$file" "$work\prog.cs"
  if ($LASTEXITCODE) { throw "could not build $file" }
}
function Package($id, $name, $colour, [bool]$game) {
  $d = "$work\$id"; New-Item -ItemType Directory -Force $d | Out-Null
  Program "$d\$id.exe"
  $i = New-Object System.Drawing.Bitmap 150, 150
  [System.Drawing.Graphics]::FromImage($i).Clear([System.Drawing.Color]::$colour); $i.Save("$d\logo.png")
  if ($game) { Set-Content "$d\MicrosoftGame.config" '<Game configVersion="1"/>' }
  Set-Content "$d\AppxManifest.xml" @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="Couch.$id" Publisher="CN=Couch" Version="1.0.0.0" ProcessorArchitecture="x64"/>
  <Properties><DisplayName>$name</DisplayName><PublisherDisplayName>Couch</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"/></Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications><Application Id="Main" Executable="$id.exe" EntryPoint="Windows.FullTrustApplication">
    <uap:VisualElements DisplayName="$name" Description="$name" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png"/>
  </Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
"@
  powershell -NoProfile -Command "Add-AppxPackage -Register '$d\AppxManifest.xml' -ErrorAction Stop"
  if ($LASTEXITCODE) { throw "could not install $name" }
}
Package TestGame 'Packaged Test Game' Firebrick $true
Package TestApp 'AAA Test App' SeaGreen $false
$loose = "$work\Loose Game"; New-Item -ItemType Directory -Force $loose | Out-Null
Program "$loose\loose.exe"
$link = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Programs'))\000 Loose Game.lnk")
$link.TargetPath = "$loose\loose.exe"; $link.WorkingDirectory = $loose; $link.Save()

cargo test --release live_packages -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'listing packages failed' }

function Ran($name) {
  $f = "$env:TEMP\couch-ran-$name"
  foreach ($n in 1..30) { if (Test-Path $f) { break }; Start-Sleep -Milliseconds 500 }
  $ok = Test-Path $f
  Write-Host "${name}: started=$ok in $(if ($ok) { Get-Content $f })"
  Start-Sleep 7 # the "Starting" screen takes no buttons but Back
  [U]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
  $ok
}
Remove-Item "$env:TEMP\couch-ran-*" -ErrorAction SilentlyContinue
$p = Open store @()
foreach ($n in 1..60) { if ((Get-Content "$env:COUCH_DATA\library.json" -Raw -ErrorAction SilentlyContinue) -match 'Couch.TestGame') { break }; Start-Sleep 1 }
Start-Sleep 2; Shot store-1-home
Key $ok; Shot store-2-game
Key $ok; $game = Ran TestGame
Key $back, $right, $right, $down, $right, $right, $right, $ok; Start-Sleep 5; Shot store-3-apps
Key $ok; Start-Sleep 3; Shot store-4-app-added
Key $ok 900; Start-Sleep 1; Shot store-4-app-options; Key $back
Key $ok; Shot store-4-app-starting; $app = Ran TestApp
Key $back, $left, $down, $right, $right, $right, $right, $right, $right, $right, $right, $right, $right, $right, $right
Shot store-5-add
Key $ok; Start-Sleep 2; Key $ok; Start-Sleep 3; Shot store-6-programs
Key $ok; Start-Sleep 1; Key $down, $down, $down, $right, $right, $right, $right, $right; Shot store-7-name
Key $ok; Start-Sleep 3; Shot store-8-added
Key $ok, $ok; $own = Ran loose
$died = $p.HasExited
if (!$died) { Stop-Process $p }
Get-Content shots\store.err
Get-Content "$env:COUCH_DATA\prefs.json"
if ($died) { throw 'the launcher died' }
if (!$game) { throw 'the packaged game did not start' }
if (!$app) { throw 'the packaged app did not start' }
if (!$own) { throw 'the loose game did not start' }
