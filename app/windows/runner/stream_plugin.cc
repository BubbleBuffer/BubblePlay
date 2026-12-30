#include "stream_plugin.h"

#include <flutter/plugin_registrar_windows.h>

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

namespace {

constexpr UINT_PTR kTickTimer = 0x42505354;  // "BPST"
constexpr UINT kTickMs = 8;
// Posted to the window when the PC's cursor has a new position to read.
constexpr UINT kCursorMessage = WM_APP + 0x42;

using ActiveFn = bool (*)();
using SetFrameCallbackFn = void (*)(void (*)());
using FrontFn = bool (*)(intptr_t*, uint32_t*, uint32_t*, uint64_t*);
using SetRectFn = void (*)(intptr_t, float, float, float, float);
using MessageFn = bool (*)(intptr_t, uint32_t, uintptr_t, intptr_t, intptr_t*);
using TickFn = void (*)(intptr_t);
using AttachFn = bool (*)(intptr_t, intptr_t);
using DetachFn = void (*)();
using SetChromeFn = void (*)(const float*, size_t);
using SetCursorCallbackFn = void (*)(void (*)());
using FollowCursorFn = void (*)(bool);
using CursorFn = bool (*)(float*, float*);
using SetPausedFn = void (*)(bool);

double Number(const flutter::EncodableMap& map, const char* key) {
  auto it = map.find(flutter::EncodableValue(key));
  if (it == map.end()) return 0;
  if (const auto* d = std::get_if<double>(&it->second)) return *d;
  if (const auto* i = std::get_if<int32_t>(&it->second)) return *i;
  if (const auto* l = std::get_if<int64_t>(&it->second)) return static_cast<double>(*l);
  return 0;
}

}  // namespace

struct StreamPlugin::Core {
  HMODULE module = nullptr;
  ActiveFn active = nullptr;
  SetFrameCallbackFn set_frame_callback = nullptr;
  FrontFn front = nullptr;
  SetRectFn set_rect = nullptr;
  MessageFn message = nullptr;
  TickFn tick = nullptr;
  AttachFn attach = nullptr;
  DetachFn detach = nullptr;
  SetChromeFn set_chrome = nullptr;
  SetCursorCallbackFn set_cursor_callback = nullptr;
  FollowCursorFn follow_cursor = nullptr;
  CursorFn cursor = nullptr;
  SetPausedFn set_paused = nullptr;

  bool ok() const {
    return module && active && set_frame_callback && front && set_rect &&
           message && tick && attach && detach && set_chrome &&
           set_cursor_callback && follow_cursor && cursor && set_paused;
  }
};

std::atomic<int64_t> StreamPlugin::marked_id_{-1};
std::atomic<flutter::TextureRegistrar*> StreamPlugin::marked_registrar_{nullptr};
std::atomic<HWND> StreamPlugin::cursor_window_{nullptr};

StreamPlugin::StreamPlugin(flutter::FlutterEngine* engine, HWND window)
    : window_(window) {
  core_ = std::make_unique<Core>();
  // The same module Dart loads through the bridge: one copy, one session slot.
  core_->module = LoadLibraryW(L"bubbleplay_app_core.dll");
  if (core_->module) {
    auto get = [&](const char* name) {
      return reinterpret_cast<void*>(GetProcAddress(core_->module, name));
    };
    core_->active = reinterpret_cast<ActiveFn>(get("bp_stream_active"));
    core_->set_frame_callback = reinterpret_cast<SetFrameCallbackFn>(
        get("bp_stream_set_frame_callback"));
    core_->front = reinterpret_cast<FrontFn>(get("bp_stream_front"));
    core_->set_rect = reinterpret_cast<SetRectFn>(get("bp_stream_set_rect"));
    core_->message = reinterpret_cast<MessageFn>(get("bp_stream_message"));
    core_->tick = reinterpret_cast<TickFn>(get("bp_stream_tick"));
    core_->attach = reinterpret_cast<AttachFn>(get("bp_stream_attach"));
    core_->detach = reinterpret_cast<DetachFn>(get("bp_stream_detach"));
    core_->set_chrome =
        reinterpret_cast<SetChromeFn>(get("bp_stream_set_chrome"));
    core_->set_cursor_callback = reinterpret_cast<SetCursorCallbackFn>(
        get("bp_stream_set_cursor_callback"));
    core_->follow_cursor =
        reinterpret_cast<FollowCursorFn>(get("bp_stream_follow_cursor"));
    core_->cursor = reinterpret_cast<CursorFn>(get("bp_stream_cursor"));
    core_->set_paused =
        reinterpret_cast<SetPausedFn>(get("bp_stream_set_paused"));
  }

  auto* registrar =
      flutter::PluginRegistrarManager::GetInstance()
          ->GetRegistrar<flutter::PluginRegistrarWindows>(
              engine->GetRegistrarForPlugin("BubbleplayStream"));
  textures_ = registrar->texture_registrar();
  channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      registrar->messenger(), "bubbleplay/stream",
      &flutter::StandardMethodCodec::GetInstance());
  channel_->SetMethodCallHandler(
      [this](const auto& call, auto result) {
        HandleCall(call, std::move(result));
      });
  if (core_->ok()) {
    marked_registrar_.store(textures_);
    core_->set_frame_callback(&StreamPlugin::OnFrame);
    cursor_window_.store(window_);
    core_->set_cursor_callback(&StreamPlugin::OnCursor);
  }
}

StreamPlugin::~StreamPlugin() {
  if (core_ && core_->ok()) {
    core_->detach();
    core_->set_frame_callback(nullptr);
    core_->set_cursor_callback(nullptr);
  }
  cursor_window_.store(nullptr);
  marked_id_.store(-1);
  marked_registrar_.store(nullptr);
  if (channel_) channel_->SetMethodCallHandler(nullptr);
  if (texture_id_ >= 0) {
    KillTimer(window_, kTickTimer);
    textures_->UnregisterTexture(texture_id_);
    texture_id_ = -1;
  }
}

// Any thread: a new picture is ready.
void StreamPlugin::OnFrame() {
  const int64_t id = marked_id_.load();
  auto* textures = marked_registrar_.load();
  if (id >= 0 && textures) textures->MarkTextureFrameAvailable(id);
}

// Any thread: the PC's cursor moved. One message per burst; the platform thread reads the newest.
void StreamPlugin::OnCursor() {
  if (HWND window = cursor_window_.load()) PostMessage(window, kCursorMessage, 0, 0);
}

void StreamPlugin::SendCursor() {
  float x = 0, y = 0;
  if (!core_->cursor(&x, &y)) return;
  channel_->InvokeMethod(
      "cursor", std::make_unique<flutter::EncodableValue>(flutter::EncodableMap{
                    {flutter::EncodableValue("x"), flutter::EncodableValue(static_cast<double>(x))},
                    {flutter::EncodableValue("y"), flutter::EncodableValue(static_cast<double>(y))}}));
}

void StreamPlugin::Sync() {
  const bool active = core_->ok() && core_->active();
  if (active && texture_id_ < 0) {
    texture_ = std::make_unique<flutter::TextureVariant>(
        flutter::GpuSurfaceTexture(
            kFlutterDesktopGpuSurfaceTypeDxgiSharedHandle,
            [this](size_t, size_t) -> const FlutterDesktopGpuSurfaceDescriptor* {
              intptr_t handle = 0;
              uint32_t width = 0, height = 0;
              uint64_t serial = 0;
              if (!core_->front(&handle, &width, &height, &serial) || !handle) {
                return nullptr;
              }
              descriptor_ = {};
              descriptor_.struct_size = sizeof(descriptor_);
              descriptor_.handle = reinterpret_cast<void*>(handle);
              descriptor_.width = width;
              descriptor_.height = height;
              descriptor_.visible_width = width;
              descriptor_.visible_height = height;
              descriptor_.format = kFlutterDesktopPixelFormatBGRA8888;
              return &descriptor_;
            }));
    texture_id_ = textures_->RegisterTexture(texture_.get());
    marked_id_.store(texture_id_);
    // The capture's per-frame step (mode switches, cursor clip).
    SetTimer(window_, kTickTimer, kTickMs, nullptr);
  } else if (!active && texture_id_ >= 0) {
    KillTimer(window_, kTickTimer);
    marked_id_.store(-1);
    const int64_t id = texture_id_;
    texture_id_ = -1;
    textures_->UnregisterTexture(id);
    texture_.reset();
  }
}

void StreamPlugin::HandleCall(
    const flutter::MethodCall<flutter::EncodableValue>& call,
    std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
  const std::string& method = call.method_name();
  if (method == "textureId") {
    Sync();
    if (texture_id_ >= 0) {
      result->Success(flutter::EncodableValue(texture_id_));
    } else {
      result->Success();
    }
  } else if (method == "videoRect") {
    if (core_->ok()) {
      if (const auto* map = std::get_if<flutter::EncodableMap>(call.arguments())) {
        core_->set_rect(reinterpret_cast<intptr_t>(window_),
                        static_cast<float>(Number(*map, "x")),
                        static_cast<float>(Number(*map, "y")),
                        static_cast<float>(Number(*map, "width")),
                        static_cast<float>(Number(*map, "height")));
      }
    }
    result->Success();
  } else if (method == "chromeRects") {
    // The session chrome over the video, physical pixels: the capture leaves
    // pointer input there to Flutter. A list of {x, y, width, height}.
    if (core_->ok()) {
      std::vector<float> rects;
      if (const auto* list = std::get_if<flutter::EncodableList>(call.arguments())) {
        for (const auto& item : *list) {
          if (const auto* map = std::get_if<flutter::EncodableMap>(&item)) {
            rects.push_back(static_cast<float>(Number(*map, "x")));
            rects.push_back(static_cast<float>(Number(*map, "y")));
            rects.push_back(static_cast<float>(Number(*map, "width")));
            rects.push_back(static_cast<float>(Number(*map, "height")));
          }
        }
      }
      core_->set_chrome(rects.data(), rects.size() / 4);
    }
    result->Success();
  } else if (method == "followCursor") {
    // The zoomed view follows the PC's cursor: wake Dart for every new position.
    if (core_->ok()) {
      if (const auto* on = std::get_if<bool>(call.arguments())) core_->follow_cursor(*on);
    }
    result->Success();
  } else if (method == "fullscreen") {
    if (const auto* on = std::get_if<bool>(call.arguments())) SetFullscreen(*on);
    result->Success();
  } else if (method == "pointer" || method == "key") {
    // Windows captures the keyboard and mouse on the window itself.
    result->Success();
  } else {
    result->NotImplemented();
  }
}

void StreamPlugin::SetFullscreen(bool on) {
  if (on == fullscreen_ || !window_) return;
  if (on) {
    MONITORINFO monitor{sizeof(MONITORINFO)};
    if (!GetWindowPlacement(window_, &saved_placement_) ||
        !GetMonitorInfo(MonitorFromWindow(window_, MONITOR_DEFAULTTONEAREST), &monitor)) {
      return;
    }
    saved_style_ = GetWindowLongPtr(window_, GWL_STYLE);
    SetWindowLongPtr(window_, GWL_STYLE, saved_style_ & ~WS_OVERLAPPEDWINDOW);
    SetWindowPos(window_, HWND_TOP, monitor.rcMonitor.left, monitor.rcMonitor.top,
                 monitor.rcMonitor.right - monitor.rcMonitor.left,
                 monitor.rcMonitor.bottom - monitor.rcMonitor.top,
                 SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
  } else {
    SetWindowLongPtr(window_, GWL_STYLE, saved_style_);
    SetWindowPlacement(window_, &saved_placement_);
    SetWindowPos(window_, nullptr, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
  }
  fullscreen_ = on;
}

void StreamPlugin::AttachChild(HWND child) {
  if (core_ && core_->ok() && child) {
    core_->attach(reinterpret_cast<intptr_t>(window_),
                  reinterpret_cast<intptr_t>(child));
  }
}

bool StreamPlugin::OnMessage(HWND hwnd, UINT message, WPARAM wparam,
                             LPARAM lparam, LRESULT* result) {
  if (!core_ || !core_->ok()) return false;
  // Minimized: nobody sees the stream. A covered or unfocused window keeps
  // running, and the message goes on as before.
  if (message == WM_SIZE) core_->set_paused(wparam == SIZE_MINIMIZED);
  if (message == kCursorMessage) {
    SendCursor();
    return true;
  }
  if (message == WM_TIMER && wparam == kTickTimer) {
    Sync();
    core_->tick(reinterpret_cast<intptr_t>(hwnd));
    return true;
  }
  intptr_t value = 0;
  if (core_->message(reinterpret_cast<intptr_t>(hwnd), message,
                     static_cast<uintptr_t>(wparam),
                     static_cast<intptr_t>(lparam), &value)) {
    *result = static_cast<LRESULT>(value);
    return true;
  }
  return false;
}
