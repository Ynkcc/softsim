use hex_literal::hex;
use softsim_core::milenage::{MilenageAuthenticator, MilenageConfig};

#[test]
fn ts35_208_test_vector() {
    let k = hex!("465B5CE8B199B49FAA5F0A2EE238A6BC");
    let opc = hex!("CD63CB71954A9F4E48A5994E37A02BAF");
    let sqn = hex!("FF9BB4D0B607");
    let auth = MilenageAuthenticator::new(MilenageConfig { k, opc, sqn });

    let rand = hex!("23553CBE9637A89D218AE64DAE47BF35");
    // AUTN = (SQN xor AK) || AMF || MAC-A；AK=AA689C648370, AMF=B9B9, MAC=4A9FFAC354DFAFB3
    let autn = hex!("55F328B43577B9B94A9FFAC354DFAFB3");
    let (res, _ck, _ik, _kc) = auth.authenticate_full(&rand, &autn).unwrap();
    assert_eq!(res, hex!("A54211D5E3BA50BF"));
}
