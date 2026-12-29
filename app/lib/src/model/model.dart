/// Hand-written models for the JSON contract shared with the Rust model in
/// `client-win/src/model.rs`.
///
/// Everything here is plain immutable Dart: no code generation. Each type has
/// [fromJson] and [toJson] and throws [FormatException] on an unknown variant.
library;

export 'action.dart';
export 'app_state.dart';
export 'common.dart';
export 'conn_error.dart';
export 'files.dart';
export 'files_drop.dart';
// Flow's Connecting variant shares its name with Link's; the link one is exported.
export 'flow.dart' hide Connecting;
export 'host.dart';
export 'json_util.dart';
export 'link.dart';
export 'pair_error_kind.dart';
export 'secure.dart';
export 'session.dart';
export 'view_parts.dart';
