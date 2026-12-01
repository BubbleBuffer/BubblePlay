# Lab: opens an Explorer window on C:\bp-lab\dropdest in the desktop session, so a native drop lands somewhere real.
New-Item -ItemType Directory -Force C:\bp-lab\dropdest | Out-Null
$sh = New-Object -ComObject Shell.Application
$sh.MinimizeAll()
Start-Sleep 1
$sh.Explore('C:\bp-lab\dropdest')
