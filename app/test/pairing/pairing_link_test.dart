import 'package:bubbleplay_app/src/pairing/pairing_link.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const appLink =
      'bubbleplay://pair?relay=https%3A%2F%2Frelay.example&pc=k7qx9m2pd4wh6r3t&code=70q1k9mxr1';

  test('the link the QR code carries gives the ID, the code and the relay', () {
    final link = parsePairingLink(appLink).link!;
    expect(link.pcId, 'K7QX-9M2P-D4WH-6R3T');
    expect(link.code, '70Q1K-9MXR1');
    expect(link.relay, 'https://relay.example');
  });

  test('the browser link takes its relay from the page address', () {
    final link =
        parsePairingLink('https://relay.example/pair#pc=K7QX9M2PD4WH6R3T&code=70Q1K9MXR1').link!;
    expect(link.pcId, 'K7QX-9M2P-D4WH-6R3T');
    expect(link.relay, 'https://relay.example');
  });

  test('a link with a bad part says which', () {
    const cases = {
      'hello': 'This is not a BubblePlay pairing link.',
      'bubbleplay://pair?pc=K7QX9M2PD4WH6R3T': 'The pairing link has no PC ID or no code.',
      'bubbleplay://pair?pc=K7QX&code=70Q1K9MXR1': 'The PC ID in the link is not valid.',
      'bubbleplay://pair?pc=K7QX9M2PD4WH6R3T&code=70Q1': 'The code in the link is not valid.',
      'bubbleplay://pair?relay=http%3A%2F%2Frelay.example&pc=K7QX9M2PD4WH6R3T&code=70Q1K9MXR1':
          'Plain http is only accepted for localhost. Use an https address.',
    };
    for (final MapEntry(key: text, value: error) in cases.entries) {
      final result = parsePairingLink(text);
      expect(result.link, isNull, reason: text);
      expect(result.error, error, reason: text);
    }
  });
}
