use super::*;

fn downloading() -> LoaderState {
    LoaderState {
        can_cancel: true,
        ..Default::default()
    }
}

#[test]
fn download_percent_is_independent_of_readiness() {
    assert_eq!(LoaderDownload::default().percent(), None);
    assert_eq!(
        LoaderDownload {
            received_bytes: 0,
            total_bytes: Some(0)
        }
        .percent(),
        None
    );
    let state = LoaderState {
        stage: LoaderStage::Preparing,
        download: LoaderDownload {
            received_bytes: 120,
            total_bytes: Some(100),
        },
        ..Default::default()
    };
    assert_eq!(state.download.percent(), Some(Percent(100.0.into())));
    assert_eq!(state.stage, LoaderStage::Preparing);
}

#[test]
fn observations_are_reactive_and_writes_do_not_change_host_state() {
    let controller = LoadingController::new();
    let attempt = controller.begin(downloading()).unwrap();
    let context = controller.context();
    let observation = context.observe();
    assert_eq!(observation.get().unwrap().download.received_bytes, 0);
    let state = LoaderState {
        download: LoaderDownload {
            received_bytes: 42,
            total_bytes: Some(100),
        },
        ..downloading()
    };
    assert!(controller.publish(&attempt, state.clone()));
    let mut state = state;
    state.update_progress(None);
    assert_eq!(observation.get(), Some(state.clone()));
    observation.set(None);
    assert_eq!(context.snapshot(), Some(state));
    let another = context.observe();
    controller.close();
    assert_eq!(another.get(), None);
    assert!(!context.cancel());
    assert!(!controller.publish(&attempt, downloading()));
}

#[test]
fn queued_actions_and_attempt_identity_reject_late_completions() {
    let controller = LoadingController::new();
    let attempt = controller.begin(downloading()).unwrap();
    let context = controller.context();
    assert!(!context.retry());
    assert!(context.cancel());
    assert!(!context.cancel());
    assert!(!controller.publish(&attempt, downloading()));
    assert_eq!(controller.take_request(), Some(LoadingRequest::Cancel));
    assert!(!controller.publish(&attempt, downloading()));
    let retry = controller
        .begin(LoaderState {
            stage: LoaderStage::Cancelled,
            can_retry: true,
            ..Default::default()
        })
        .unwrap();
    assert!(context.retry());
    assert_eq!(controller.take_request(), Some(LoadingRequest::Retry));
    let next = controller.begin(downloading()).unwrap();
    assert!(!controller.publish(&retry, downloading()));
    assert!(controller.publish(&next, downloading()));
    let unrelated = LoadingController::new();
    unrelated.begin(downloading());
    assert!(!unrelated.publish(&next, downloading()));
}

#[test]
fn dropping_owner_invalidates_existing_observations_and_actions() {
    let controller = LoadingController::new();
    controller.begin(downloading());
    let context = controller.context();
    let observation = context.observe();
    assert!(observation.get().is_some());
    drop(controller);
    assert!(observation.get().is_none());
    assert!(context.snapshot().is_none());
    assert!(!context.cancel());
}

#[test]
fn expression_state_has_structured_optional_download_fields() {
    let state = LoaderState {
        download: LoaderDownload {
            received_bytes: 42,
            total_bytes: Some(100),
        },
        ..Default::default()
    };
    let controller = LoadingController::new();
    let attempt = controller.begin(state.clone()).unwrap();
    let variable = controller.context().as_variable();
    let mut state = state;
    state.update_progress(None);
    assert_eq!(variable.get_as_pax_value(), state.to_pax_value());
    assert!(controller.publish(&attempt, downloading()));
    let mut current = downloading();
    current.percent = Some(Percent((0.67 * 42.).into()));
    assert_eq!(variable.get_as_pax_value(), current.to_pax_value());
}

#[test]
fn attempts_own_their_clocks_and_progress() {
    let controller = LoadingController::new();
    controller.advance(5000);
    let token = controller.begin(downloading()).unwrap();
    let ctx = controller.context();
    let read = || ctx.snapshot().unwrap();
    assert_eq!(read().percent, None);
    assert_eq!(read().attempt, 0);
    controller.advance(5020);
    assert_eq!(read().stage_elapsed_ms, 20);
    let prepare = |value: f64| LoaderState {
        stage: LoaderStage::Preparing,
        mount: LoaderMount {
            percent: Some(Percent(value.into())),
        },
        ..Default::default()
    };
    controller.publish(&token, prepare(60.));
    assert_eq!(read().stage_elapsed_ms, 0);
    controller.advance(5028);
    controller.publish(&token, prepare(5.));
    assert_eq!(read().mount.percent, Some(Percent(60.0.into())));
    assert_eq!(read().elapsed_ms, 28);
    assert_eq!(read().stage_elapsed_ms, 8);
    controller.publish(&token, prepare(100.));
    assert!(read().percent.unwrap().0.to_float() < 100.);
    controller.publish(
        &token,
        LoaderState {
            stage: LoaderStage::Ready,
            ..Default::default()
        },
    );
    assert_eq!(read().percent, Some(Percent(100.0.into())));
    assert_eq!(read().mount.percent, read().percent);
    let next = controller
        .begin(LoaderState {
            attempt: 1,
            ..downloading()
        })
        .unwrap();
    assert!(!controller.publish(&token, prepare(50.)));
    assert_eq!(read().attempt, 1);
    assert_eq!(read().elapsed_ms, 0);
    assert_eq!(read().percent, None);
    assert!(controller.publish(&next, prepare(5.)));
    assert_eq!(read().attempt, 1);
}

#[test]
fn cancellation_retires_the_token_without_losing_attempt_progress() {
    let controller = LoadingController::new();
    let context = controller.context();
    let token = controller
        .begin(LoaderState {
            stage: LoaderStage::Preparing,
            mount: LoaderMount {
                percent: Some(Percent(41.0.into())),
            },
            ..downloading()
        })
        .unwrap();
    controller.advance(320);
    let before = context.snapshot().unwrap();
    assert!(context.cancel());
    assert_eq!(controller.take_request(), Some(LoadingRequest::Cancel));
    controller.begin(LoaderState {
        stage: LoaderStage::Cancelled,
        can_retry: true,
        ..Default::default()
    });
    assert!(!controller.publish(&token, downloading()));
    let stopped = context.snapshot().unwrap();
    assert_eq!(stopped.elapsed_ms, 320);
    assert_eq!(stopped.stage_elapsed_ms, 0);
    assert_eq!(stopped.mount, before.mount);
    assert_eq!(stopped.percent, before.percent);
}
