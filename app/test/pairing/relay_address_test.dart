import 'package:bubbleplay_app/src/pairing/relay_address.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  // What the person types, and the one form the core takes (null: refused, with a reason).
  const cases = <String, String?>{
    'relay.example': 'https://relay.example',
    'https://relay.example': 'https://relay.example',
    'https://relay.example/': 'https://relay.example',
    'wss://relay.example/host-ws': 'https://relay.example',
    '  Relay.Example:443  ': 'https://relay.example',
    'relay.example:8443': 'https://relay.example:8443',
    'http://localhost:8787': 'http://localhost:8787',
    'ws://127.0.0.1:8787': 'http://127.0.0.1:8787',
    'http://[::1]:8787': 'http://[::1]:8787',
    'http://relay.example': null,
    'ws://relay.example': null,
    'ftp://relay.example': null,
    'https://user@relay.example': null,
    'https://relay.example/other': null,
    'https://relay.example?x=1': null,
    'https://relay.example#x': null,
    'https://re lay': null,
    '': null,
  };

  test('every form the person may type becomes the one form the core uses', () {
    for (final MapEntry(key: input, value: origin) in cases.entries) {
      final result = normaliseRelay(input);
      expect(result.origin, origin, reason: '"$input"');
      expect(result.error == null, origin != null, reason: '"$input"');
    }
  });

  test('relayDisplay shows the origin without https://', () {
    expect(relayDisplay('https://relay.example'), 'relay.example');
    expect(relayDisplay('http://localhost:8787'), 'http://localhost:8787');
  });
}
