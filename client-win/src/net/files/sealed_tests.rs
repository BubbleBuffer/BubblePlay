//! The file cases of `fixtures/relay-e2ee-contract.json`, as the app's sealer and opener see them.

use bp_device_key::phase2::{
    E2eDirection, FileSealer, CAP_FILE, CAP_MEDIA, FILE_CHUNK, SALT_LEN,
};

use super::super::hash::Sha256;
use super::*;
use crate::net::media_e2e::tests::Fixture;

const OFFER: &str = "0123456789abcdef0123456789abcdef";
const ITEM: u32 = 1;
const TID: u32 = 7;

fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new().expect("sha256");
    assert!(hasher.update(bytes));
    wire::hex(&hasher.finish().expect("digest"))
}

/// The DATA payloads the PC would send for `size` bytes of the fixture's content rule.
fn pc_payloads(seal: &FileSeal, salt: [u8; SALT_LEN], size: usize) -> Vec<Vec<u8>> {
    let mut sealer = FileSealer::new(
        &seal.keys,
        E2eDirection::PcToViewer,
        OFFER,
        u64::from(ITEM),
        size as u64,
        salt,
    )
    .expect("sealer");
    let bytes = content(size);
    (0..sealer.chunk_count() as usize)
        .map(|seq| {
            let head = wire::encode(wire::DATA, TID, seq as u32, &[]);
            let from = (seq * FILE_CHUNK).min(size);
            let to = ((seq + 1) * FILE_CHUNK).min(size);
            sealer
                .seal_chunk(head.try_into().unwrap(), &bytes[from..to])
                .expect("seal")
        })
        .collect()
}

#[test]
fn file_chunks_follow_the_contract_and_every_refusal_ends_the_transfer() {
    let fixture = Fixture::load();
    let file = &fixture.json["file"];
    let size = file["size"].as_u64().unwrap() as usize;
    let salt: [u8; SALT_LEN] = fixture.bytes(&["file", "saltHex"]).try_into().unwrap();
    let seal = |peer: &[&str]| fixture.session(peer).file_seal();

    // A host that lists no `file-aead-v1` (an old one) leaves transfers plain.
    assert!(seal(&[]).is_none());
    assert!(seal(&[CAP_MEDIA]).is_none());
    let sealed = seal(&[CAP_FILE]).expect("both sides listed the cap");

    // Upload: the app's chunks are the contract's bytes, and the OFFER is the contract's placeholder.
    let batch = file["batchId"].as_str().unwrap();
    let index = file["batchIndex"].as_u64().unwrap();
    let mut up = UpSeal::with_salt(&sealed, batch, index, size as u64, salt).unwrap();
    let bytes = content(size);
    assert_eq!(sha256(&bytes), file["contentSha256Hex"].as_str().unwrap());
    for (seq, expected) in file["chunks"].as_array().unwrap().iter().enumerate() {
        let from = (seq * FILE_CHUNK).min(size);
        let to = ((seq + 1) * FILE_CHUNK).min(size);
        let packet = up.data(TID, seq as u32, &bytes[from..to]).unwrap();
        assert_eq!(wire::hex(&packet[..wire::HEADER]), expected["headerHex"].as_str().unwrap());
        assert_eq!(packet.len() - wire::HEADER, expected["payloadLength"].as_u64().unwrap() as usize);
        assert_eq!(sha256(&packet[wire::HEADER..]), expected["payloadSha256Hex"].as_str().unwrap());
    }
    let real = wire::Meta {
        name: "report.pdf".into(),
        size: size as u64,
        mime: "application/pdf".into(),
        mtime_ms: 5,
        purpose: "paste".into(),
        batch_id: batch.into(),
        batch_index: index,
        batch_count: file["placeholderOffer"]["batchCount"].as_u64().unwrap(),
        drop: None,
    };
    assert_eq!(placeholder(&real).to_json(), file["placeholderOffer"]);

    // Download: what opens, and what is refused.
    let good = pc_payloads(&sealed, salt, size);
    let mut tampered = good.clone();
    *tampered[1].last_mut().unwrap() ^= 1;
    let plain: Vec<Vec<u8>> = bytes.chunks(FILE_CHUNK).map(<[u8]>::to_vec).collect();
    // (name, payloads delivered with their seq, transfer item, salt seen on a media socket,
    // the check that must refuse the last one; `None` = all open and the transfer finishes)
    let cases: Vec<Case> = vec![
        ("opens", vec![(0, good[0].clone()), (1, good[1].clone())], ITEM, false, None),
        ("tampered", vec![(0, good[0].clone()), (1, tampered[1].clone())], ITEM, false, Some("e2ee-open")),
        ("replayed", vec![(0, good[0].clone()), (0, good[0].clone())], ITEM, false, Some("e2ee-counter")),
        ("reordered", vec![(1, good[1].clone())], ITEM, false, Some("e2ee-counter")),
        ("plain-when-agreed", vec![(0, plain[0].clone())], ITEM, false, Some("e2ee-open")),
        ("file-swapped", vec![(0, good[0].clone())], 0, false, Some("e2ee-open")),
        ("salt-seen-on-media", vec![(0, good[0].clone())], ITEM, true, Some("e2ee-salt")),
        ("cut-off", vec![(0, good[0].clone())], ITEM, false, Some("e2ee-incomplete")),
    ];
    for (name, delivered, item, media_salt, check) in cases {
        let sealed = seal(&[CAP_FILE]).unwrap();
        if media_salt {
            sealed.with_seen(|seen| seen.admit(&salt)).expect("admit");
        }
        let mut down = DownSeal::new(&sealed, OFFER, item, size as u64).unwrap();
        let (last, before) = delivered.split_last().unwrap();
        for (seq, payload) in before {
            assert!(down.open(TID, *seq, payload).is_ok(), "{name}: setup");
        }
        let opened = down.open(TID, last.0, &last.1);
        let verdict = match (&opened, check) {
            // The last chunk of an unfinished file opens; the end of the transfer is what refuses.
            (Ok(_), Some("e2ee-incomplete")) => down.finish().map_err(sealed_check),
            (Ok(_), _) => down.finish().map_err(sealed_check),
            (Err(error), _) => Err(sealed_check(*error)),
        };
        match check {
            None => assert_eq!(verdict, Ok(()), "{name}"),
            Some(check) => assert_eq!(verdict, Err(check), "{name}"),
        }
        if opened.is_err() {
            assert!(down.open(TID, 0, &good[0]).is_err(), "{name}: dead after a refusal");
        }
    }

    // The same salt on a second transfer of the session is refused.
    let mut second = DownSeal::new(&sealed, OFFER, ITEM, size as u64).unwrap();
    assert!(second.open(TID, 0, &good[0]).is_ok());
    let mut again = DownSeal::new(&sealed, OFFER, ITEM, size as u64).unwrap();
    assert_eq!(again.open(TID, 0, &good[0]).map_err(sealed_check), Err("e2ee-salt"));
}

/// (name, payloads delivered with their seq, transfer item, salt seen on a media socket, the
/// check that must refuse the last one; `None` = all open and the transfer finishes)
type Case<'a> = (&'a str, Vec<(u32, Vec<u8>)>, u32, bool, Option<&'a str>);

fn sealed_check(error: bp_device_key::phase2::E2eError) -> &'static str {
    check(error)
}
