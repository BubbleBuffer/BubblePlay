import 'package:bb_ui/bb_ui.dart';

import '../model/model.dart';
import 'connection_status.dart';

/// A measurement with at most one decimal, no trailing ".0".
String oneDecimal(double value) => value == value.roundToDouble()
    ? value.toStringAsFixed(0)
    : value.toStringAsFixed(1);

String _text(String value) => value.isEmpty ? '-' : value;

String _mbps(double value) => value > 0 ? '${oneDecimal(value)} Mbps' : '-';

/// Over WSS there are no RTP packets to measure, so jitter and loss are left out.
bool _hasRtp(Stats stats) => stats.route.isNotEmpty;

/// "Work" or "Game": what the stream is set up for, as the web viewer's report writes it.
String _mode(Session session) => session.mode == StreamMode.game ? 'game' : 'work';

String _capture(Session session) => session.captured ? 'captured' : 'released';

/// The rows of the stream panel: the web viewer's HUD and report values the client measures.
List<Metric> sessionMetrics(Session session, {required double zoom}) {
  final stats = session.stats;
  return [
    Metric('Resolution', _text(stats.resolution)),
    Metric('Frame rate', '${oneDecimal(stats.fps)} fps'),
    Metric('Bitrate', _mbps(stats.bitrateMbps)),
    Metric('Latency', '${stats.rttMs} ms'),
    if (_hasRtp(stats)) Metric('Jitter', '${oneDecimal(stats.jitterMs)} ms'),
    if (_hasRtp(stats)) Metric('Loss', '${oneDecimal(stats.lossPercent)} %'),
    Metric('Decode', '${oneDecimal(stats.decodeMs)} ms'),
    Metric('Dropped', '${stats.dropped}'),
    Metric('Transport', _text(stats.transport)),
    if (_hasRtp(stats)) Metric('Route', stats.route),
    Metric('Codec', _text(stats.codec)),
    if (stats.encryption.isNotEmpty) Metric('Encryption', stats.encryption),
    Metric('Zoom', '${zoom.toStringAsFixed(1)}×'),
  ];
}

/// The text of Settings, Diagnostics, Copy report: the web viewer's report (`diagnosticsReport` in
/// `worker/public/receiver.js`) with the values this client has, in its sections and columns. It
/// holds measurements only, no keys, codes, tokens, names or addresses.
String diagnosticsReport(Session session, {required double zoom}) {
  final stats = session.stats;
  String row(String name, String value) => '${name.padRight(12)}$value';
  return [
    'TRANSPORT',
    row('state', connectionStatus(session).label),
    row('route', stats.route.isNotEmpty ? stats.route : _text(stats.transport)),
    row(
      'rtt/jitter',
      '${stats.rttMs} / ${_hasRtp(stats) ? oneDecimal(stats.jitterMs) : '-'}',
    ),
    row('loss', _hasRtp(stats) ? '${oneDecimal(stats.lossPercent)} %' : '-'),
    '',
    'VIDEO',
    row('decoder', _text(stats.codec)),
    row('dimensions', _text(stats.resolution)),
    row('fps', oneDecimal(stats.fps)),
    row('bitrate', _mbps(stats.bitrateMbps)),
    row('decode', '${oneDecimal(stats.decodeMs)} ms'),
    row('dropped', '${stats.dropped}'),
    '',
    'INPUT',
    row('mode', _mode(session)),
    row('capture', _capture(session)),
    '',
    'VIEWPORT',
    row('zoom', '${zoom.toStringAsFixed(1)}x'),
  ].join('\n');
}
