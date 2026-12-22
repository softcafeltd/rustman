use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Instant;

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};
use rustman_core::capture::{Capture, CapturedBody, MAX_REQUEST_BODY, MAX_RESPONSE_BODY};

use super::{BoxError, ProxyEvent, Running};

/// A request body, copied as it is sent on.
pub(super) struct RequestRecorder<B> {
    pub(super) body: B,
    pub(super) copy: Arc<Mutex<CapturedBody>>,
}

impl<B> Body for RequestRecorder<B>
where
    B: Body<Data = Bytes> + Unpin,
{
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(context);
        if let Poll::Ready(Some(Ok(frame))) = &frame
            && let Some(data) = frame.data_ref()
        {
            self.copy
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(data, MAX_REQUEST_BODY);
        }
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// An exchange being recorded. Reports itself once, when dropped, so one
/// that breaks off is reported too.
pub(super) struct Recording {
    pub(super) running: Running,
    pub(super) capture: Capture,
    pub(super) request_body: Arc<Mutex<CapturedBody>>,
    pub(super) started: Instant,
}

impl Recording {
    pub(super) fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let mut capture = std::mem::take(&mut self.capture);
        capture.request_body = std::mem::take(
            &mut *self
                .request_body
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        capture.timings.total_ms = self.elapsed_ms();
        capture.finished = true;
        let _ = self
            .running
            .events
            .send(ProxyEvent::Captured(Box::new(capture)));
    }
}

/// A response body, copied into its recording as it is passed on.
pub(super) struct ResponseRecorder<B: Body> {
    pub(super) body: B,
    pub(super) recording: Option<Recording>,
}

impl<B: Body> Drop for ResponseRecorder<B> {
    fn drop(&mut self) {
        if let Some(recording) = &mut self.recording
            && !self.body.is_end_stream()
        {
            recording
                .capture
                .error
                .get_or_insert_with(|| "The client stopped reading the response".to_owned());
        }
    }
}

impl<B> Body for ResponseRecorder<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(context) else {
            return Poll::Pending;
        };
        Poll::Ready(match frame {
            None => {
                self.recording = None;
                None
            }
            Some(Err(error)) => {
                let error: BoxError = error.into();
                if let Some(mut recording) = self.recording.take() {
                    recording.capture.error = Some(format!("The response broke off: {error}"));
                }
                Some(Err(error))
            }
            Some(Ok(frame)) => {
                if let Some(recording) = &mut self.recording
                    && let Some(data) = frame.data_ref()
                {
                    recording.capture.response_body.add(data, MAX_RESPONSE_BODY);
                }
                Some(Ok(frame))
            }
        })
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}
