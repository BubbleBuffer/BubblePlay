part of 'action.dart';

/// The variants that act on the running session; throws on an unknown name.
Action sessionAction(JsonVariant variant) {
  switch (variant.name) {
    case 'DenySecurePrompt':
      return const DenySecurePrompt();
  }
  throw FormatException('Unknown Action variant: ${variant.name}');
}

/// Deny: ask the PC to close the prompt on the secure desktop.
class DenySecurePrompt extends Action {
  const DenySecurePrompt();

  @override
  Object? toJson() => 'DenySecurePrompt';
}
