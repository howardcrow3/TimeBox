use super::*;

#[test]
fn only_the_right_key_and_place_open_it() {
    let ring = Keyring::default();
    let locked = ring.private.lock_change(Stream::Private, b"buy milk");
    assert_eq!(
        *ring.private.open_change(Stream::Private, &locked).unwrap(),
        b"buy milk"
    );
    assert!(ring.private.open_change(Stream::Shared, &locked).is_err());
    assert!(ring.shared.open_change(Stream::Private, &locked).is_err());
    for n in 0..locked.len() {
        let mut bad = locked.clone();
        bad[n] ^= 1;
        assert!(
            ring.private.open_change(Stream::Private, &bad).is_err(),
            "byte {n}"
        );
    }
    for short in 0..locked.len() {
        assert!(ring
            .private
            .open_change(Stream::Private, &locked[..short])
            .is_err());
    }
    let copy = ring.private.lock_copy(Stream::Private, 7, b"all");
    assert!(ring.private.open_copy(Stream::Private, 7, &copy).is_ok());
    assert!(ring.private.open_copy(Stream::Private, 8, &copy).is_err());
}

#[test]
fn a_removed_device_cannot_open_what_comes_after() {
    let old = Keyring::default();
    let mut new = old.clone();
    new.renew();
    let before = old.private.lock_change(Stream::Private, b"before");
    let after = new.private.lock_change(Stream::Private, b"after");
    assert!(new.private.open_change(Stream::Private, &before).is_ok());
    assert!(matches!(
        old.private.open_change(Stream::Private, &after),
        Err(Error::NewerKey)
    ));
}

#[test]
fn a_keyring_opens_only_on_the_device_it_was_locked_to() {
    let (mine, other, ring) = (Device::new(), Device::new(), Keyring::default());
    let locked = ring.lock_to(&mine.public()).unwrap();
    assert!(Keyring::unlock(&mine, &locked).unwrap() == ring);
    assert!(Keyring::unlock(&other, &locked).is_err());
    let again = Device::from_text(&mine.to_text()).unwrap();
    assert!(Keyring::unlock(&again, &locked).unwrap() == ring);
    assert!(Keyring::from_text(r#"{"private":[],"shared":[]}"#).is_err());
}

#[test]
fn a_connection_gets_the_shared_keys_alone() {
    let (ai, ring) = (Lockbox::new(), Keyring::default());
    let keys = Keys::unlock(&ai, &ring.shared.lock_to(&ai.public()).unwrap()).unwrap();
    let private = ring.private.lock_change(Stream::Private, b"mine");
    let shared = ring.shared.lock_change(Stream::Shared, b"ours");
    assert!(keys.open_change(Stream::Shared, &shared).is_ok());
    assert!(keys.open_change(Stream::Private, &private).is_err());
}

#[test]
fn a_signature_covers_the_whole_request() {
    let d = Device::new();
    let id = d.public().id();
    let s = d.sign("POST", "/v1/changes", 5, b"body");
    assert!(verify(&id, "POST", "/v1/changes", 5, b"body", &s));
    assert!(!verify(&id, "GET", "/v1/changes", 5, b"body", &s));
    assert!(!verify(&id, "POST", "/v1/space", 5, b"body", &s));
    assert!(!verify(&id, "POST", "/v1/changes", 6, b"body", &s));
    assert!(!verify(&id, "POST", "/v1/changes", 5, b"other", &s));
    assert!(!verify(
        &Device::new().public().id(),
        "POST",
        "/v1/changes",
        5,
        b"body",
        &s
    ));
    assert!(!verify("nonsense", "POST", "/v1/changes", 5, b"body", "x"));
}

#[test]
fn codes_forgive_typing_but_not_mistakes() {
    let r = Recovery::new();
    let code = r.code();
    let sloppy = code
        .to_lowercase()
        .replace('-', " ")
        .replace('0', "o")
        .replace('1', "l");
    let back = Recovery::from_code(&sloppy).unwrap();
    assert_eq!(back.device().public(), r.device().public());
    let first = if code.starts_with('A') { "B" } else { "A" };
    assert!(Recovery::from_code(&format!("{first}{}", &code[1..])).is_err());
    assert!(Recovery::from_code("").is_err());
    assert!(Recovery::from_code("ééé").is_err());

    let link = LinkCode::new().code();
    assert_eq!(link.len(), 19);
    let again = LinkCode::from_code(&link.to_lowercase()).unwrap();
    assert_eq!(again.code(), link);
    assert!(LinkCode::from_code(&link[..14]).is_err());
}

#[test]
fn the_service_cannot_pass_off_keys_of_its_own() {
    let (code, wrong) = (LinkCode::new(), LinkCode::new());
    let (new, other) = (Device::new().public(), Device::new().public());
    let seal = code.seal(&new);
    assert!(code.fits(&new, &seal));
    assert!(!code.fits(&other, &seal) && !wrong.fits(&new, &seal));

    let mut ring = Keyring::default();
    for secret in [code.secret(), Recovery::new().secret()] {
        let proof = ring.vouch(&secret);
        ring.renew();
        assert!(ring.vouched(&secret, &proof).is_ok());
        assert!(Keyring::default().vouched(&secret, &proof).is_err());
        // An AI has the shared keys, and that is not enough.
        let half = Keyring {
            private: Keys::new(),
            shared: ring.shared.clone(),
        };
        assert!(half.vouched(&secret, &proof).is_err());
        assert!(ring.vouched(&wrong.secret(), &proof).is_err());
    }
}

#[test]
fn a_keyring_only_grows() {
    let old = Keyring::default();
    let mut new = old.clone();
    new.renew();
    assert!(new.follows(&old) && old.follows(&old) && !old.follows(&new));
    assert!(!Keyring::default().follows(&old));
    assert_eq!(new.mail_key(), old.mail_key());
}

#[test]
fn both_devices_show_one_number_and_only_then_trust_each_other() {
    let ring = Keyring::default();
    let phone = Device::new();
    let me = phone.public();
    let asker = Asker::new();
    let promise = asker.promise(&me);
    let answer = ring.answer(&me, &promise);
    // Any device that is in answers the same.
    assert_eq!(ring.clone().answer(&me, &promise), answer);
    let shown = number(&me, &asker.nonce(), &answer);
    assert_eq!((shown.len(), shown.as_bytes()[3]), (7, b' '));

    let proof = ring.vouch(&ring.asker(&me, &asker.nonce()).unwrap());
    ring.vouched(&asker.secret(&phone, &answer).unwrap(), &proof)
        .unwrap();

    // Someone in between has other keys on one side, so the numbers differ and the proof fails.
    let theirs = Keyring::default();
    let false_answer = theirs.answer(&me, &promise);
    assert_ne!(number(&me, &asker.nonce(), &false_answer), shown);
    let false_secret = asker.secret(&phone, &false_answer).unwrap();
    assert!(ring.vouched(&false_secret, &proof).is_err());
    let other = Device::new().public();
    assert_ne!(ring.answer(&other, &promise).nonce, answer.nonce);
    assert_ne!(asker.promise(&other), promise);
}
