# The hosted runner has no NVIDIA driver, so there are no driver DLLs to dump. Import libraries are built from
# the export names so the host links. Run from the repository root; used by checks.yml and the e2e workflow.
$ErrorActionPreference = 'Stop'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vsPath = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vsPath) { throw 'No Visual Studio with C++ tools found.' }
$msvc = Get-ChildItem (Join-Path $vsPath 'VC\Tools\MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1
$lib = Join-Path $msvc.FullName 'bin\Hostx64\x64\lib.exe'
$out = Join-Path $PWD 'host/sdk-stub'
New-Item -ItemType Directory -Force $out | Out-Null
$libraries = [ordered]@{
  nvEncodeAPI = @{ dll = 'nvEncodeAPI64'; exports = 'NvEncodeAPICreateInstance NvEncodeAPIGetMaxSupportedVersion NvToolCreateInterface NvToolDestroyInterface NvToolGetApiFunctionCount NvToolGetApiID NvToolGetApiNames NvToolGetInterface NvToolSetApiID NvToolSetInterface' }
  nvcuvid = @{ dll = 'nvcuvid'; exports = 'CreateEncoderInterface NvToolCreateInterface NvToolDestroyInterface NvToolGetApiFunctionCount NvToolGetApiID NvToolGetApiNames NvToolGetInterface NvToolSetApiID NvToolSetInterface __std_2U4S4U_X08 __std_4U4S4U_X04 cuvidConvertYUVToRGB cuvidConvertYUVToRGBArray cuvidCreateDecoder cuvidCreateVideoParser cuvidCreateVideoSource cuvidCreateVideoSourceW cuvidCtxLock cuvidCtxLockCreate cuvidCtxLockDestroy cuvidCtxUnlock cuvidDecodePicture cuvidDestroyDecoder cuvidDestroyVideoParser cuvidDestroyVideoSource cuvidGetDecodeStatus cuvidGetDecoderCaps cuvidGetSourceAudioFormat cuvidGetSourceVideoFormat cuvidGetVideoFrameSurface cuvidGetVideoSourceState cuvidMapVideoFrame cuvidMapVideoFrame64 cuvidParseVideoData cuvidPrivateOp cuvidReconfigureDecoder cuvidSetVideoSourceState cuvidUnmapVideoFrame cuvidUnmapVideoFrame64' }
}
foreach ($name in $libraries.Keys) {
  $def = Join-Path $out "$name.def"
  @("LIBRARY $($libraries[$name].dll)", 'EXPORTS') + ($libraries[$name].exports -split ' ') | Set-Content -Path $def -Encoding ascii
  & $lib /def:$def /machine:x64 /nologo "/out:$(Join-Path $out "$name.lib")"
  if ($LASTEXITCODE -ne 0) { throw "lib.exe failed for $name" }
}
