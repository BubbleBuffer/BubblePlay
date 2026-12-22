# Fonts

Atkinson Hyperlegible Next, Fragment Mono and Bricolage Grotesque are bundled
under the SIL Open Font License 1.1; retain the notices in `licenses/`.
The gallery registers these families in its pubspec and loads the same files
in `test/flutter_test_config.dart`, so golden screenshots draw real text.
The kit's `Ico` icons are drawn by its own painters, so tests load no icon
font package.
