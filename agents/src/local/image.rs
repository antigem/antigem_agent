use super::*;
use antigem_media::{
    pixels,
    request::{self, Action, Grant, ImageProfile},
};
use antigem_store::MediaState;

struct Inputs<'a> {
    store: &'a SqlStore,
    granted: Vec<ArtifactId>,
}
impl Drop for Inputs<'_> {
    fn drop(&mut self) {
        for id in &self.granted {
            let _ = self.store.release(id);
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) async fn generate(
    run: &Run,
    store: &SqlStore,
    client: &Client,
    privacy: &Privacy,
    role: &Role,
    profile: &ImageProfile,
    model: &str,
    task: &Assignment,
    snapshot: &snapshot::Snapshot,
    out: &mut Findings,
) -> Result<()> {
    let mut inputs = Inputs {
        store,
        granted: vec![],
    };
    if !snapshot.attachments.is_empty() {
        let parent = run
            .coordinator()
            .parent_store(snapshot.session.as_ref())?
            .ok_or(Error::WrongBinding)?;
        for image in &snapshot.attachments {
            let input = pixels::load(&parent, image)?;
            let copy = store.publish("image/png", input.as_bytes(), image.bytes)?;
            inputs.granted.push(copy.id)
        }
    }
    let action = if inputs.granted.is_empty() {
        Action::Generate
    } else {
        Action::Edit
    };
    let prompt = role
        .instructions
        .as_ref()
        .map_or_else(|| task.text.clone(), |s| format!("{s}\n\n{}", task.text));
    let plan = request::prepare(
        store,
        profile,
        request::Request {
            id: task.nonce.clone(),
            action,
            model: model.into(),
            prompt,
            source: inputs.granted.first().cloned(),
            mask: inputs.granted.get(1).cloned(),
            count: 1,
        },
        privacy,
        client.now(),
    )?;
    let preview = plan.preview();
    let body = plan.plan().approval_text(128 << 10)?;
    if !run
        .ask(
            "image_request",
            body,
            run.now()
                .saturating_add(preview.expires_at.saturating_sub(client.now())),
        )
        .await?
    {
        return Err(Error::Denied);
    }
    let grant = Grant {
        approval: preview.approval.clone(),
        actor: store.actor().clone(),
        request: task.nonce.clone(),
        destination: preview.destination.clone(),
        model: model.into(),
        allow_pixels: !inputs.granted.is_empty(),
        allow_hosted: preview.hosted_parent.is_some(),
        max_micros: preview.amount_micros,
    };
    let job = plan.approve(store, grant, client.now())?;
    let (tx, mut rx) = mpsc::channel(4);
    let (retry, mut questions) = mpsc::channel::<u64>(1);
    let mut uploaded = false;
    let output = {
        let work = job.run_child(
            store,
            client,
            privacy,
            &mut rx,
            || run.cooldown(run.now()),
            |notice| {
                match notice {
                    Notice::Started { number, .. } => {
                        run.attempt(*number, run.now())?;
                        uploaded = false;
                    }
                    Notice::Progress(Stage::Upload) if !uploaded => {
                        run.upload(run.now())?;
                        uploaded = true;
                    }
                    Notice::Response { status: 429, hint } => {
                        let ms = match hint {
                            Hint::Delay(ms) => *ms,
                            _ => profile.recovery.initial_delay_ms,
                        };
                        if ms > 0 {
                            run.rate_limited(run.now(), ms)?;
                        }
                    }
                    Notice::Retry {
                        ask: true,
                        delay_ms,
                    } => retry.try_send(*delay_ms).map_err(|_| Error::Busy)?,
                    _ => {}
                }
                Ok(())
            },
        );
        tokio::pin!(work);
        loop {
            tokio::select! {
                output=&mut work=>break output?,
                Some(delay)=questions.recv()=>{
                    let approve=run.ask("retry",format!("Retry the same image request after {delay} ms"),run.now().saturating_add(60000)).await?;
                    tx.send(if approve{Control::ApproveRetry}else{Control::DisableRetries}).await.map_err(|_|Error::Interrupted)?;
                }
                _=run.stopped()=>{let _=tx.try_send(Control::Cancel);break work.await?}
            }
        }
    };
    let receipt = output.receipt;
    out.artifacts = receipt.outputs;
    out.summary = output.text.unwrap_or_else(|| {
        format!(
            "Image operation {:?}. {} artifact(s).",
            receipt.state,
            out.artifacts.len()
        )
    });
    out.evidence
        .push(format!("Media receipt {}", receipt.request.as_str()));
    if uploaded {
        let charge = match receipt.charged_micros {
            Some(n) => Charge::Reported(n),
            None if receipt.state == MediaState::Complete => {
                Charge::Estimated(receipt.amount_micros)
            }
            None => return Err(Error::DeliveryUnknown),
        };
        let (input, output) = receipt.usage.unwrap_or_default();
        run.settle(charge, input, output, run.now())?
    }
    if let Some(error) = output.error {
        return Err(error);
    }
    if receipt.state != MediaState::Complete {
        return Err(Error::DeliveryUnknown);
    }
    Ok(())
}
