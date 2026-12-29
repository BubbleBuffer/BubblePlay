# bb_ui API cheat sheet

The app is on bb_ui 0.52.1 (git tag `v0.52.0`, pinned in `app/pubspec.yaml` and for the `bb_lints`
plugin in `app/analysis_options.yaml`). The root setup, tokens and "Intents and Actions" below are
current. The component sections from
`buttons.dart` on were checked against 0.15.2, buttons and text fields against 0.39.0: in 0.8 every size there is a token (`ControlSize`,
`IconSize`, `Space`, a `context.type` role) instead of a number, `mobile` parameters are gone
([migration guide](https://github.com/BubbleBuffer/bb-ui/blob/v0.52.1/docs/migration-0.8.md)),
and since 0.12 controls take an `intent:` instead of `onTap`, `onChanged`, `onSelect` or
`onDismiss` ([guide](https://github.com/BubbleBuffer/bb-ui/blob/v0.52.1/docs/migration-0.12.md)).
When a signature here disagrees with the source, the source wins.

## Intents and Actions

A control says what it does with an `Intent`; an `Actions` widget above it runs it. A control with no
enabled Action draws itself disabled, so a command that is sometimes unavailable is an `IntentAction`
with an `enabled` guard, not a null callback.

- `ActIntent(action)` (`app/lib/src/app_intents.dart`) carries one of the core's actions (`model/action.dart`). The `Actions` in `BubblePlayApp` sends it through `AppController.act`, so every screen and route sees it. Two are the same action when their JSON forms are equal. The same file holds `DismissErrorIntent` and `RefreshCoreIntent`, the two controller commands that are not core actions.
- Anything else is an Intent named beside the screen that owns the state, with the `Actions` (using `IntentAction`) in that screen's build. Intents with a payload extend `ValueIntent`, so the control inventory can tell them apart.
- A button that only closes its route sends Flutter's `DismissIntent`; bb-ui's modal, sheet and screen routes answer it.
- Routes opened with `showModalPanel`, `showSheet` or `showPickerSheet` also see the `Actions` above the context that opened them.

Source: `packages/bb_ui/lib` of the bb-ui git dependency (pinned in `app/pubspec.lock`) (barrel `bb_ui.dart`).
Tokens: `packages/bb_tokens/lib/tokens.dart` (re-exported by bb_ui). Every widget class accepts `key` (omitted from the lines below).

## Root setup

- No Material anywhere. Imports are `widgets`, `services`, `gestures`, `rendering`.
- Root is a `WidgetsApp`, not `MaterialApp`. Its `builder` wraps the Navigator in `SizeClassScope` and `AppTheme` (see `app/lib/src/app.dart`):

```dart
builder: (context, child) => MediaQuery.withClampedTextScaling(
  maxScaleFactor: maxTextScale, // app_tokens.dart
  child: LayoutBuilder(
    builder: (context, constraints) => SizeClassScope(
      sizeClass: SizeClass.forWidth(constraints.maxWidth),
      child: AppTheme(
        colors: dark ? AppColors.darkTheme : AppColors.light,
        density: env.isWindows ? Density.pointer : Density.touch,
        child: child!,
      ),
    ),
  ),
),
```

- Two separate questions replace 0.7's `FormFactor` / `context.mobile`:
  - `Density` (pointer or touch) sets control heights, icon sizes, row padding and the type ramp. The app picks it from the platform (`AppEnv.isWindows`), so goldens get pointer on the desktop pictures and touch on the phone ones. Read it as `context.touch` or, better, `context.metrics.*`.
  - `SizeClass` (compact below 600, medium below 1000, expanded) sets layout: sheet or panel, full-screen flow or centred pane, list alone or list beside details. Read it as `context.sizeClass`, `context.adaptive(...)`, or lay a component out by its own width with `AdaptiveLayout`.
- Context accessors (`ThemeX`): `context.colors`, `context.type` (TypeScale), `context.density`, `context.metrics`, `context.touch`, `context.sizeClass`, `context.adaptive(...)`.
- Light/dark: the host passes `AppColors.light` or `AppColors.darkTheme` and rebuilds. `AppColors.dark` is a bool field.
- Fonts: the host registers the three families: `sansFamily = 'Atkinson Hyperlegible Next'`, `monoFamily = 'Fragment Mono'`, `displayFamily = 'Bricolage Grotesque'`.
- Icons: bb_ui draws its own icon set (`Ico`) and no longer brings `lucide_icons_flutter`. The golden
  config loads only the bundled text families.
- Fully transparent colour: use `kTransparent` (`Colors.transparent` is Material).

## Tokens (bb_tokens, via bb_ui `tokens.dart`)

Widgets never write a number for spacing, size, type, stroke, opacity, colour or duration. The
`bb_lints` analyzer plugin (enabled in `app/analysis_options.yaml`) enforces it; run
`dart analyze --fatal-infos` in `app/` (without path arguments: neither `flutter analyze` nor
`dart analyze lib test` reports plugin diagnostics). Values particular to BubblePlay (pane widths,
the settings panel, the video backdrop) live in `app/lib/src/app_tokens.dart`, the one place the
lint accepts raw values.

- `AppColors`: roles `bgPrimary bgSecondary bgTertiary bgElevated bgHover bgPressed bgSelectedBlock textSelection`; `textPrimary textSecondary textTertiary textDisabled`; `iconPrimary iconSecondary iconTertiary`; `border borderSubtle borderStrong borderTranslucent divider`; `accent accentHover accentInk onAccent focus` (`accentInk` is accent-coloured text, `onAccent` the ink on an accent fill); `inlineCodeBg inlineCodeText overlay desk`; `okBg infoBg attnBg dangerBg`; shadows `shadow shadowHover shadowStack`.
- `Space`: `hair 2, xxs 4, xs 6, sm 8, md 12, lg 16, xl 24, xxl 32, xxxl 48`. Gaps between siblings: `Gap(Space.x)` or the parent's `spacing:`.
- `ControlSize` (heights): `xs 24, sm 28, md 32, dense 34, lg 36, xl 44, standard 46, xxl 48`. `IconSize`: `xs 14, sm 16, md 18, lg 20, xl 24, xxl 28`.
- `Stroke`, `Alpha`, `Widths` (`popover 220` ... `form 420`, `sheet 480`, `content 720`), `Heights`, `Sizes` (`tile 40`, `qr 200`, ...).
- `Layout`: `topbarHeight 44`, `gutter 16`, `sheetHeight .85`, ...
- `Radii`: `sm 4, md 6, lg 10, sheet 12`; `ctl`, `field`, `panel`, `pill`.
- `Motion`: `fast 140ms, standard 220ms, sheet 250ms, wiggle 200ms`, plus `hoverDelay`, `linger`, `confirm`, `toast`, `warm`, `spin`. `Motion.of(context)` is zero when reduce-motion is on.
- Type: roles of `context.type` (`pageTitle display h1 h2 h3 title body item ui uiSmall caption micro code codeSmall`). Helpers: `ts(TypeSpec, Color, {Weight? weight, bool mono})`, `tsDisplay(TypeSpec, Color, {Weight weight = Weight.display})`, `tsNumeral(NumeralSize, Color)`.
- Give text-bearing boxes a minimum height (`ConstrainedBox(constraints: BoxConstraints(minHeight: ...))`), not a fixed one: bb_ui's controls grow with the system text size. `app/test/screens/adaptive_matrix_test.dart` renders the main screens at eight widths, both densities and three text sizes and fails on any overflow.

## buttons.dart

- `Button` is the one button. Its looks: `Button.primary` (accent fill), `Button.secondary` (bordered), `Button.quiet` (text on a hover surface), `Button.danger` (bordered, for a destructive step) and `Button.destructive` (filled). All take `{required String label, required Intent intent, ControlSize? size, Ico? icon, bool expand = false, String? tooltip, bool busy = false, bool touchTarget = true, String? semanticLabel, bool? open}`; `open` draws a chevron for what the button opens; with no enabled Action for `intent` the button draws disabled.
- `Button.icon(Ico icon, {required Intent intent, ControlSize? size, IconSize? glyph, Color? color, bool selected = false, double? width, String? semanticLabel, String? tooltip, String? command, bool busy = false, ButtonTone tone, bool fill, bool outline})`: icon only; the tooltip defaults to `semanticLabel`.
- Without a `size` a filled or bordered button is 36 px by pointer and 48 by touch, a quiet or icon-only one 28. Give a `size` only where a row needs one.
- `StacksCheckbox({required bool checked, double size = Sizes.checkbox, Intent Function(bool checked)? intent, Color? fill, Color? ink})`: the shared task box; with no `intent` it is read-only.

## fields.dart and CodeField

- `PlainField({required TextEditingController controller, required FocusNode focusNode, required TextStyle style, required String placeholder, ValueChanged<String>? onChanged, ValueChanged<String>? onSubmitted, bool autofocus = false, TextInputAction textInputAction = TextInputAction.search, List<TextInputFormatter>? inputFormatters, TextCapitalization textCapitalization = TextCapitalization.none, bool autocorrect = true, TextInputType? keyboardType, String? semanticLabel, Widget? leading})`: single-line EditableText field.
- `SearchField({required TextEditingController controller, required FocusNode focusNode, required ValueChanged<String> onChanged, String? placeholder, Key? fieldKey})`: search pill with clear button.
- `FieldFrame({required Widget child, double? height, EdgeInsetsGeometry padding = const EdgeInsets.symmetric(horizontal: Space.sm)})`: border and focus ring around any field.
- `CodeField({required TextEditingController controller, required List<int> groups, String separator = '-', String placeholder = '', String? semanticLabel, ValueChanged<String>? onChanged, ValueChanged<String>? onSubmitted, bool autofocus = false, Key? fieldKey})`: monospace upper-case code entry; separators are inserted as the person types or pastes (e.g. `groups: [4, 4, 4, 4]`).
- `CodeFormatter(List<int> groups, {String separator = '-'})` extends `TextInputFormatter`; `String codeCharacters(String text, List<int> groups)`; `String formatCode(String text, List<int> groups, {String separator = '-'})`: the same rules without the widget (pairing/code_field.dart).
- `Field({TextEditingController? controller, FocusNode? focusNode, String? label, String placeholder = '', bool obscured = false, int? minLines, int? maxLines = 1, bool autofocus = false, bool keepHint = false, bool invalid = false, bool clearOnEscape = false, Key? fieldKey, String? semanticLabel, ValueChanged<String>? onChanged, ValueChanged<String>? onSubmitted, ...})`: the boxed text field, with its label above it. `obscured: true` is a passphrase, `maxLines` above 1 grows the box with the text, null without a limit.
- `Labelled({required String label, required Widget child, String? hint, String? error, bool keepHint = false})`: the same label, hint and error around a control that is not a `Field`.

## feedback.dart

- `enum NoticeKind { info, success, attention, danger }`
- `NoticeBanner({required String message, String? title, NoticeKind kind = NoticeKind.info, List<Widget> actions = const [], Intent? intent})`: inline message; `intent` is the close button (null draws none).
- `EmptyState({required Ico icon, required String title, String? message, Widget? action})`: empty list or screen.
- `ToastCard({required String title, String? message, Widget? content, Ico? icon, double? progress, double width = Widths.form})`: the card alone.
- `ToastHandle` (public class; `dismiss()`): returned by
- `ToastHandle showToast(BuildContext context, {required Widget Function(BuildContext context, double? progress) builder, Duration duration = Motion.toast, Alignment alignment = Alignment.topCenter, EdgeInsets margin = const EdgeInsets.only(top: Space.xxxl), bool showProgress = true})`: root overlay, removes itself.

## modal.dart

- `Future<T?> showModalPanel<T>(BuildContext context, WidgetBuilder builder, {double width = Widths.content, double height = Heights.dialog, bool shrink = false})`: centred panel; Escape or a barrier tap closes it.
- `Future<bool> showConfirm(BuildContext context, {required String title, String? message, Widget? body, required String confirmLabel, String cancelLabel = 'Cancel', bool danger = false, bool sideBySide = false})`: completes true when confirmed.
- `ConfirmBox({required String title, String? message, Widget? body, required String confirmLabel, required ValueChanged<bool> onDone, String cancelLabel = 'Cancel', bool danger = false, bool sideBySide = false})`: the dialog body used by showConfirm.
- `Future<bool> showFeedbackSheet(BuildContext context, {required String details, required Future<void> Function(FeedbackMessage message) onSend, Uint8List? screenshot, List<String> kinds = const [], FeedbackAttachment? attachment, Pattern? mark, String sendLabel = 'Send', String failure})`: the feedback form, from `package:bb_ui/feedback_sheet.dart`. It filters nothing: `details` is shown as given and `message.text` comes back as typed. `feedback_controller.dart` does the filtering and storing.
- `Future<T?> pushScreen<T>(BuildContext context, WidgetBuilder builder, {String? name, bool fromLeft = false, bool bidirectional = false, bool swipeBack = true})`: mobile full-screen page route.
- `ScreenScaffold({required String title, required Widget body, List<Widget> actions = const []})`: 44 px bar with back, title, actions.
- `Spinner({IconSize size = IconSize.sm, Color? color})`: rotating arc for work in progress.
- `InputBox({required Widget child, double? height})`: bordered input box.
- `PanelRow({required Widget child, Intent? intent, bool selected = false, EdgeInsetsGeometry? padding})`: tappable panel list row; with no `intent` it is plain.

## sheet.dart

- `Future<T?> showSheet<T>(BuildContext context, WidgetBuilder builder)`: bottom sheet.
- `SheetSurface({required List<Widget> children, String? title, Widget? footer})`: rounded top, grab handle, drag down to close; the title with its close button and the footer stay in view.
- `SheetHeader(String text)`: grey group label.
- `SheetItem({required String label, required Intent intent, Ico? icon, Widget? leading, bool selected = false, bool danger = false})`: 48 px row.

## picker_sheet.dart

- `Future<T?> showPickerSheet<T>(BuildContext context, WidgetBuilder builder, {double desktopWidth = Widths.sheet, double desktopHeight = Heights.dialog, bool shrink = true, bool desktopScroll = false, double? sheetHeightFactor, String? title})`: phone gets a bottom sheet, desktop a modal panel. With a `title` the builder returns only the content.
- `PickerSearch({required TextEditingController controller, required FocusNode focusNode, required ValueChanged<String> onChanged, String? placeholder, Key? fieldKey})`: plain class, not a widget.
- `PickerGroup({required String label, required List<Widget> children})`: grouped rows under a grey label.
- `PickerSheet({required Widget list, Widget? header, Widget? above, PickerSearch? search, double? listHeight = Heights.list, EdgeInsetsGeometry listPadding = const EdgeInsets.fromLTRB(Space.sm, 0, Space.sm, Space.md), Key? listKey, Widget? footer})`: the picker layout.

## menu.dart

- `Future<T?> showPopover<T>(BuildContext context, Rect anchor, WidgetBuilder builder)`: popover under `anchor`.
- `Rect globalRectOf(BuildContext context)`: anchor rect for showPopover (SelectButton uses it too).
- `MenuSurface({required Widget child, double? radius, EdgeInsetsGeometry? padding, double? width})`: elevated menu surface.
- `MenuHeader(String text)`: grey label at the top of a section.
- `MenuItem({required String label, required Intent intent, Ico? icon, Widget? leading, Widget? trailing, bool selected = false, bool danger = false, VoidCallback? onHover, bool firstLine = false})`: one menu row.
- `MenuSeparator()`: hairline.
- `MenuList({required List<Widget> children, double width = Widths.menu, String? header})`: menu on a MenuSurface.

## lines.dart

- `HLine({Color? color, double indent = 0})`: horizontal rule.
- `VLine({double height = Sizes.rule})`: vertical rule.

## marked_list.dart

- `MarkedRow({required String label, required Color colour, Intent? intent, bool dot = false, bool small = false, bool oneLine = false, TextStyle? labelStyle, Widget? trailing, Widget? detail, EdgeInsetsGeometry padding = const EdgeInsets.symmetric(vertical: Space.xs)})`: mark, label, trailing, detail.
- `MarkedList({required List<MarkedRow> rows, bool divided = false})`: column of rows, optional hairlines.

## key_chord.dart and palette Keycap

- `KeyChord(List<String> keys)`: shortcut as keycaps joined by "+".
- `Keycap(String label, {Color? color, bool raised = false})` (palette/command_palette.dart:384): one key box.

## hover.dart

- `Hover({required Widget child, VoidCallback? onTap, VoidCallback? onLongPress, VoidCallback? onSecondaryTap, double radius = Radii.md, BorderRadius? borderRadius, bool selected = false, Color? selectedColor, EdgeInsetsGeometry padding = EdgeInsets.zero, MouseCursor cursor = SystemMouseCursors.click, Color? hoverColor, ValueChanged<bool>? onHoverChanged, double lift = 1, List<BoxShadow>? shadow, List<BoxShadow>? hoverShadow, Color? background, Color? hoverBackground, Color? pressedBackground, BoxBorder? border})`: hover and focus surface for any row or tile.

## icons.dart and bubble_icons.dart

- `enum Ico` (182 values, icons.dart:9-192), the kit's own icon set: plus grip chevronLeft chevronRight chevronDown search page compose home inbox more trash arrowUp arrowDown turnInto duplicate link indent outdent keyboardHide undo bullets numbers todo quote code divider text check comment star clock settings sidebar close sendHorizontal hourglass terminal folder chevronUp monitor monitorPlay laptop server copy pencil refresh info circleCheck circleAlert triangleAlert pointer pointerClick activity gauge volume logOut gamepad qrCode globe radio arrowRight lock userCheck keyboard minus maximize eye eyeOff square circle hand slash pentagon redo folderOpen save sun moon upload download fileCode rotateCw rotateCcw flipHorizontal flipVertical grid group ungroup magnet crop zoomIn zoomOut gitCommit rectangleHorizontal layers panelRight timerReset shapes library smartphone spline filePlus link2 unlink2 scissors squareDashed play pause stop arrowLeftRight pipette slidersHorizontal palette folderPlus sparkles scanLine scanEye scan camera power split crosshair minimize2 wifiOff unplug tv clipboardPaste ban penTool hexagon focus pin pinOff cpu wrench bookOpen plug externalLink keyRound loader shieldCheck cloud tablet panelLeftClose messageSquareText messagesSquare image panelLeftOpen folderPen gitBranch layoutPanelLeft menu bot filePen messageCircleQuestion reply arrowLeft circleX listChecks history foldVertical atSign attach bell bellOff bookmark calendar heart help layoutGrid mail mapPin mic paw shield smile tag unlock user users wifi.
- `Icon20(Ico icon, {IconSize size = IconSize.lg, required Color color, bool filled = false, bool mono = false})`: the kit icon at the size in the colour; `mono: true` keeps it one colour on an accent fill; `filled: true` fills the outline (a filled star).
- `void paintIco(Canvas canvas, Ico icon, Rect rect, Color color, {Color? bean, bool filled = false})` and `const IcoPainter(Ico icon, Color color, {Color? bean, bool filled = false})`: for CustomPainters; leave `bean` null for a mono icon, `beanColor(AppColors c, Color color)` gives the apricot detail colour in plain ink.

## routes.dart

- `Route<T> pageRoute<T>(WidgetBuilder builder, {required bool slide, required MotionDurations motion, RouteSettings? settings, bool desktopSheet = false, bool fromLeft = false, bool bidirectional = false, bool swipeBack = true})`: the route pushScreen uses.
- `AppScrollBehavior()` (const): no glow overscroll, thin desktop scrollbar.

## section_header.dart

- `SectionHeader(String title, {String? subtitle, Widget? trailing, bool large = true})`: display-face title.
- `SectionLabel(String text, {Ico? icon})`: small label above a group.

## settings_controls.dart

- `SettingsHeading(String text, {double top = 0, bool primary = false})`: section title with hairline.
- `SettingsRow({required String label, String? description, Widget? trailing, bool stack = false})`: label and description with a trailing control.
- `Toggle({required bool value, required Intent Function(bool value) intent, String? semanticLabel})`: 30x18 switch.
- `SelectButton<T>({required T value, required List<T> options, required String Function(T) labelOf, required Intent Function(T value) intent, String? title, ControlSize? size})`: value plus chevron that opens a popover.
- `CopyableText(String text, {Key? textKey, bool inline = false, TypeSpec? type, Color? color})`: text with copy, in the code role unless `type` is given.
- `CopyButton(String text, {ControlSize size = ControlSize.xs, IconSize glyph = IconSize.sm})`: copies `text`, then shows a check.

## selection.dart

- `NoteSelectionControls extends TextSelectionControls`, and the instance `noteSelectionControls`: selection handles and toolbar for EditableText without Material.

## reference_chip.dart

- `ReferenceChip({String? label, List<String> segments = const [], required Color colour, Intent? intent})`: small colour-dot label for a place in running text.

## stack_card.dart

- `FoldableStackCard({required Color edge, required String title, String? label, Key? faceKey, Widget? peek, Widget? body, Widget? Function(bool open)? footer, bool stacked = false, bool initiallyOpen = false, bool? open, ValueChanged<bool>? onOpenChanged, int titleMaxLines = 2})`: folding card; `open` makes it controlled.
- `FooterAction({required String label, required Intent intent, bool main = false})`: quiet footer action.

## tooltip.dart

- `AppTooltip({required String label, String? shortcut, String? command, required Widget child})`: hover tooltip (500 ms delay, 1500 ms touch linger). The host sets `AppTooltip.commandShortcuts` (`List<SingleActivator>? Function(String id)`); the default returns null.
- `String shortcutLabel(SingleActivator a)` ("Ctrl+Shift+F"); `String? commandShortcutLabel(String id)`.

## devices/

- `enum StatusKind { online, offline, active, attention, danger, neutral }`; `StatusPill(String label, {StatusKind kind = StatusKind.neutral, Ico? icon})`: status pill.
- `DeviceRow({required Ico icon, required String title, Widget? status, String? id, List<String> meta = const [], Widget? trailing, bool selected = false, bool framed = false, bool accent = false, String? semanticLabel, Intent? intent})`: device list row, or a bordered block when `framed`.
- `KeyValueRow(String label, String value, {bool mono = false, double labelWidth = Sizes.labelColumn})`: label and value pair.
- `DetailPanel({required String title, String? eyebrow, String? id, List<Widget> rows = const [], List<Widget> actions = const []})`: facts about the selected item.

## pairing/

- `enum CodeDisplaySize { medium, large }` (NumeralSize `md` and `lg`: 22 and 44 px).
- `CodeDisplay(String code, {required List<int> groups, String separator = '-', CodeDisplaySize size = CodeDisplaySize.medium, Color? color})`: large monospace code in groups.
- `OneTimeCode(String code, {required List<int> groups, String separator = '-', String? label, String? caption})`: code to type on another device, with copy.
- `ComparisonNumber(String digits, {int group = 3, String? label, String? caption})`: number two devices compare.
- `QrFrame({required Widget child, double size = Sizes.qr, String? caption})`: light quiet-zone square; statics `QrFrame.paper`, `QrFrame.ink`.
- `CodeField`, `CodeFormatter`, `codeCharacters`, `formatCode`: see fields above.

## palette/

- `PaletteCommand({required String id, required String title, required Intent intent, String subtitle = '', String? group, String? shortcutLabel, bool enabled = true, String? disabledReason, Ico? icon, Key? rowKey})`: plain class.
- `Future<PaletteCommand?> showCommandPalette(BuildContext context, {required List<PaletteCommand> commands, String initialQuery = '', String placeholder = 'Search commands…', String emptyNote = 'No matching commands'})`: opens the palette; completes with the command run, or null.
- `CommandPalette({required List<PaletteCommand> commands, required ValueChanged<PaletteCommand> onRun, required VoidCallback onClose, String initialQuery = '', String placeholder = 'Search commands…', String emptyNote = 'No matching commands', Key? fieldKey, bool autofocus = true})`: the panel itself, for hosts that place it.
- `FuzzyMatch? fuzzyMatch(String query, String text)`; `FuzzyMatch(int score, List<TextRange> ranges)` (fields `score`, `ranges`).

## search/

- `enum SearchTitleTone { normal, muted, standIn }`
- `SearchResult({required String id, required String title, SearchTitleTone titleTone = SearchTitleTone.normal, int titleMaxLines = 1, List<TextRange> titleHighlights = const [], String secondary = '', Key? secondaryKey, String snippet = '', Key? snippetKey, List<TextRange> snippetHighlights = const [], Ico? icon, Widget? leading, String? typeLabel, Key? rowKey})`: one row, a neutral view model.
- `SearchResultSection({required String id, required String label, required List<SearchResult> results})`
- `SearchTypeChip({required String id, required String label, required bool selected, required Intent intent, bool removable = false})`
- `List<TextRange> termHighlights(String text, List<String> terms)`: case-insensitive literal ranges.
- `HighlightedText(String text, {required TextStyle style, List<TextRange> highlights = const [], int maxLines = 1})`
- `SearchResultRow({required SearchResult result, required Intent intent, bool showTypeLabel = false})`; `static double extent(Metrics m)` (`m.tallRow`: 72 or 64).
- `SearchGroupHeader(SearchResultSection section)`
- `SearchResultsList({required List<SearchResultSection> sections, required ValueChanged<SearchResult> onPick, int? active, bool? showActive, EdgeInsets padding = EdgeInsets.zero})`
- `SearchTypeChips({required List<SearchTypeChip> chips})`
- `SearchPanel({required TextEditingController controller, required ValueChanged<String> onQueryChanged, required ValueChanged<SearchResult> onPick, required List<SearchResultSection>? sections, Key? fieldKey, String? placeholder, Widget? filters, String idleNote = '', String emptyNote = 'No results', String? narrowedNote, String? correction, String correctionPrefix = 'Showing results for ', Object? selectionResetKey})`: field, filters slot, grouped results; Up, Down and Enter.

## session/

- `EdgeTab({required String label, String? value, Color? mark, bool opened = false, required Intent intent})`: resting tab on the top edge.
- `EdgeStrip({required List<Widget> groups})`: open strip with seams between groups.
- `EdgeStrip.docked({required List<Widget> items, bool pinLast = false, Widget? above, Widget? below, bool labelled = false})`: the bar along the bottom edge; `labelled` puts each name under its icon in equal widths.
- `EdgeStripButton({required Ico icon, String? label, String? semanticLabel, bool selected = false, bool signal = false, bool menu = false, required Intent intent})`: strip control.
- `Metric(String label, String value)` (const); `Sparkline(List<double> values, {double height = Sizes.sparkline, Color? color})`.
- `MetricsPanel({required String title, required List<Metric> metrics, String? hint, List<double> trend = const [], String? trendCaption, String? trendValue, double width = Widths.panel})`: evidence panel with sparkline.
- `DisplayInfo({required String id, required String label, required int width, required int height, int x = 0, int y = 0, String? detail})`: one screen in its own pixel coordinates.
- `DisplayPicker({required List<DisplayInfo> displays, required String selectedId, required Intent Function(DisplayInfo display) intent, String title = 'Show display', String? subtitle, String shownLabel = 'Showing', Widget? footer, double width = Widths.picker, bool autofocus = false})`: screens as a map and a list; keys 1 to 9 pick.

## Golden test helpers

- The package ships none. `packages/bb_ui/test/` (code_field, device_components, palette, search, tooltip) each wrap widgets in `AppTheme(...)` and `WidgetsApp(...)` by hand.
- `apps/gallery/test/flutter_test_config.dart`: `Future<void> testExecutable(FutureOr<void> Function() testMain)` binds the test binding and loads the three bundled families from `assets/fonts/`; bb_ui draws its own icons, so no icon font package is loaded.
- Golden tests `apps/gallery/test/*_golden_test.dart` are tagged `@Tags(['golden'])`. They pump `GalleryApp(initialBrightness: ..., scene: GalleryScene.x)` (`package:bb_ui_gallery/gallery.dart`; `GalleryScene { primitives, search, palette, devices, session, editor }`) at widths 1000 and 390 (the palette's at 1600 and 390), then call `matchesGoldenFile('goldens/<name>.png')`. Run `flutter test --tags golden` in `apps/gallery`. Baselines come from the pinned Linux CI runner (`docs/verification.md`).
