package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.PairingFailure

/** What the pairing form shows for a failed pairing, and the reason it acts on (not the wording). */
internal fun failureKind(reason: PairingFailure): String = when (reason) {
    PairingFailure.Refused -> "CodeRefused"
    PairingFailure.ConnectionLost, PairingFailure.Timeout -> "RelayUnreachable"
    else -> "Other"
}

internal fun failureText(reason: PairingFailure): String = when (reason) {
    PairingFailure.Refused ->
        "The relay did not accept the code. Check the PC ID and the code, and that the pairing window on the PC is open."
    PairingFailure.ProofMismatch -> "The PC did not prove it knows the code. Check the code and try again."
    PairingFailure.PcKeyInvalid -> "The PC's ID or key is not valid. Check the PC ID."
    PairingFailure.ConnectionLost, PairingFailure.Timeout ->
        "The relay could not be reached. Check the relay address and the network."
}
