# Runs in the desktop session: a topmost window that logs every key it receives as "<Ctrl> <Alt> <Shift> <Key>"
# to C:\bp-lab\keys.log, so the lab can see which key combination the host injected.
Add-Type -AssemblyName System.Windows.Forms
$log = 'C:\bp-lab\keys.log'
Set-Content -Path $log -Value '' -Encoding ascii
$form = New-Object Windows.Forms.Form
$form.Text = 'bp-key-probe'
$form.TopMost = $true
$form.KeyPreview = $true
$form.StartPosition = 'Manual'
$form.Location = New-Object Drawing.Point(200, 150)
$form.Size = New-Object Drawing.Size(500, 300)
$form.Add_KeyDown({ param($s, $e) Add-Content -Path $log -Value ("{0} {1} {2} {3}" -f $e.Control, $e.Alt, $e.Shift, $e.KeyCode) -Encoding ascii; $e.SuppressKeyPress = $true })
$form.Add_Shown({ $form.Activate() })
[void]$form.ShowDialog()
