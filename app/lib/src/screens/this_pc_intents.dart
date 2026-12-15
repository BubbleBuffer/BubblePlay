import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

/// Closes the message about an ended pairing or a failed save.
class DismissDevicesNoticeIntent extends Intent {
  const DismissDevicesNoticeIntent();
}

/// Asks the host to start pairing a new device.
class StartDevicePairingIntent extends Intent {
  const StartDevicePairingIntent();
}

/// Asks the host to stop the pairing in progress.
class CancelDevicePairingIntent extends Intent {
  const CancelDevicePairingIntent();
}

/// Answers a pairing request: deny it.
class DenyPairRequestIntent extends ValueIntent {
  const DenyPairRequestIntent(this.requestId);

  final String requestId;

  @override
  List<Object?> get props => [requestId];
}

/// Answers a pairing request: allow it.
class AllowPairRequestIntent extends ValueIntent {
  const AllowPairRequestIntent(this.requestId);

  final String requestId;

  @override
  List<Object?> get props => [requestId];
}

/// Asks to revoke a paired device, after a confirm.
class RevokeDeviceIntent extends ValueIntent {
  const RevokeDeviceIntent(this.deviceId);

  final String deviceId;

  @override
  List<Object?> get props => [deviceId];
}

/// Sets whether the PC asks its owner each time a paired device connects.
class SetDeviceAskFirstIntent extends ValueIntent {
  const SetDeviceAskFirstIntent(this.deviceId, this.ask);

  final String deviceId;
  final bool ask;

  @override
  List<Object?> get props => [deviceId, ask];
}

/// Copies the pairing link (the one the QR code carries) and says so.
class CopyPairingLinkIntent extends Intent {
  const CopyPairingLinkIntent();
}
