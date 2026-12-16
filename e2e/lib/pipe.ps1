# An observer on the host's Devices pipe (see docs/app/devices-pipe.md): it only reads what the host sends, so the
# tests can check what the host itself says (pairing code, link, number, device list) next to what the app shows.
class DevicesPipe {
  [System.IO.Pipes.NamedPipeClientStream]$Pipe
  [System.IO.StreamReader]$Reader
  [System.Collections.Generic.List[object]]$Events
  $Pending

  DevicesPipe() {
    $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $this.Pipe = [System.IO.Pipes.NamedPipeClientStream]::new('.', "bubbleplay-devices-v1-$sid-$($script:HostPipeSuffix)", [System.IO.Pipes.PipeDirection]::InOut, [System.IO.Pipes.PipeOptions]::Asynchronous)
    $this.Pipe.Connect(10000)
    $this.Reader = [System.IO.StreamReader]::new($this.Pipe, [System.Text.UTF8Encoding]::new($false))
    $this.Events = [System.Collections.Generic.List[object]]::new()
  }

  # Reads for up to $ms; stores every complete event.
  [void] Pump([int]$ms) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
      if ($null -eq $this.Pending) { $this.Pending = $this.Reader.ReadLineAsync() }
      $left = $ms - [int]$sw.ElapsedMilliseconds
      if ($left -lt 0) { $left = 0 }
      if (-not $this.Pending.Wait($left)) { return }
      $line = $this.Pending.Result
      $this.Pending = $null
      if ($null -eq $line) { throw 'the Devices pipe was closed by the host' }
      if ($line.Trim()) { $this.Events.Add(($line | ConvertFrom-Json)) }
      if ($sw.ElapsedMilliseconds -ge $ms) { return }
    }
  }

  # The newest event of a type that arrived after position $after (use Mark() before the action).
  [int] Mark() { $this.Pump(50); return $this.Events.Count }

  [object] WaitFor([string]$type, [int]$after, [int]$timeoutMs) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
      for ($i = $after; $i -lt $this.Events.Count; $i++) { if ($this.Events[$i].type -eq $type) { return $this.Events[$i] } }
      if ($sw.ElapsedMilliseconds -ge $timeoutMs) { return $null }
      $this.Pump(200)
    }
    return $null
  }

  [object] Last([string]$type) {
    for ($i = $this.Events.Count - 1; $i -ge 0; $i--) { if ($this.Events[$i].type -eq $type) { return $this.Events[$i] } }
    return $null
  }

  # A command for the host, as the app sends it (docs/app/devices-pipe.md): allow, deny, revoke, startPairing, ...
  [void] Send([hashtable]$Command) {
    $line = ($Command | ConvertTo-Json -Compress) + "`n"
    $bytes = [System.Text.UTF8Encoding]::new($false).GetBytes($line)
    $this.Pipe.Write($bytes, 0, $bytes.Length); $this.Pipe.Flush()
  }

  [void] Close() { try { $this.Pipe.Dispose() } catch { } }
}

function Open-DevicesPipe { [DevicesPipe]::new() }
