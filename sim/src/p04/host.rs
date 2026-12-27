use super::*;
use antigem_engine::host::View;
use antigem_providers::{
    host::HostExchange,
    plan::{Preparation, Preset as ProfilePreset, Profile},
    privacy::Privacy,
};

pub(super) fn run(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let mut engine = s.engine(vec![], 1).unwrap();
    let caps = HostCapabilities {
        host: s.binding().host.clone(),
        generation: 1,
        available: vec![
            Capability::History,
            Capability::Cancel,
            Capability::Streaming,
        ],
        max_batch_bytes: 4096,
    };
    let mut view = View::attach(s.binding(), &caps, 1, 1, 0).unwrap();
    o.check(
        View::attach(s.binding(), &caps, 2, 3, 0).is_err(),
        "ABI mismatch",
    )?;
    let clock = Clock::default();
    let bytes = encode(&command(&s, "submit")).unwrap();
    let receipt = view.submit(&mut engine, &actor(), &bytes, clock).unwrap();
    o.check(
        view.submit(&mut engine, &actor(), &bytes, clock).unwrap() == receipt,
        "one durable receipt",
    )?;
    let mut p = Profile::preset(
        ProfilePreset::Blank,
        "https://host.invalid/chat".into(),
        "fixture".into(),
    );
    p.credential = None;
    p.stream = false;
    p.revision = 7;
    let plan = Preparation {
        privacy: &Privacy::default(),
        schemas: &Default::default(),
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .prepare(&p, engine.request().unwrap())
    .unwrap();
    let id = engine.dispatch(clock).unwrap();
    let mut transport = HostExchange::open(
        plan.authorize(1, 0).unwrap(),
        id.clone(),
        1,
        0,
        Privacy::default(),
    )
    .unwrap();
    let mut sent = vec![];
    loop {
        let mut buf = [0; 11];
        let n = transport.upload(&id, 1, sent.len(), &mut buf).unwrap();
        if n == 0 {
            break;
        }
        sent.extend_from_slice(&buf[..n]);
    }
    o.check(
        sent == br#"{"messages":[{"content":"synthetic","role":"user"}],"model":"fixture"}"#,
        "expected host bytes",
    )?;
    o.requests += 1;
    transport.headers(&id, 1, 200).unwrap();
    let body = include_bytes!("../../cases/chat.json");
    o.check(
        transport.receive(&id, 2, 0, body).is_err() && transport.receive(&id, 1, 10, body).is_err(),
        "owner and offset fence",
    )?;
    for (index, chunk) in body.chunks(13).enumerate() {
        transport.receive(&id, 1, index as u64 * 13, chunk).unwrap();
    }
    for frame in transport.finish(&id, 1).unwrap().frames {
        engine.receive(&id, frame, clock).unwrap();
    }
    o.check(transport.finish(&id, 1).is_err(), "no late terminal")?;
    let batch = view.batch(&engine).unwrap();
    let page: Page = decode(&batch).unwrap();
    o.check(
        batch.len() <= 4096 && page.events.len() > 1 && view.batch(&engine).unwrap() == batch,
        "batch and lost acknowledgment",
    )?;
    o.check(
        view.acknowledge(page.cursor + 1) == Err(Error::CursorGap),
        "invalid ack",
    )?;
    view.acknowledge(page.cursor).unwrap();
    let next: Page = decode(&view.batch(&engine).unwrap()).unwrap();
    o.check(
        next.events.first().is_none_or(|e| e.seq == page.cursor + 1),
        "resume cursor",
    )?;
    o.metrics =
        json!({"events":page.events.len(),"batchBytes":batch.len(),"requestBytes":sent.len()});
    Ok(())
}
