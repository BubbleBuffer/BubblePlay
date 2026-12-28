import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_intents.dart';
import '../model/model.dart';

/// Picks the monitor new sessions start on.
class DefaultMonitorRow extends StatelessWidget {
  const DefaultMonitorRow({super.key, required this.saved, this.savedName = '', required this.monitors});

  /// The selector of the saved monitor; null leaves it to the host.
  final String? saved;

  /// What the saved monitor was called, for when the host does not list it now.
  final String savedName;
  final List<Monitor> monitors;

  @override
  Widget build(BuildContext context) {
    // The host's choice is '' here: SelectButton takes null for "nothing chosen yet" and for a
    // dismissed menu. A saved monitor the host does not list now stays in the choices.
    final names = <String, String>{
      '': "Host's choice",
      for (final monitor in monitors) monitor.selector: monitor.name,
    };
    if (saved case final saved?) names.putIfAbsent(saved, () => savedName.isEmpty ? saved : savedName);
    return SettingsRow(
      label: 'Default monitor for new sessions',
      trailing: SelectButton<String>(
        key: const ValueKey('session-default-monitor'),
        title: 'Default monitor',
        value: saved ?? '',
        options: names.keys.toList(),
        labelOf: (selector) => names[selector]!,
        intent: (selector) => ActIntent(SetDefaultMonitor(selector.isEmpty ? null : selector)),
      ),
    );
  }
}
