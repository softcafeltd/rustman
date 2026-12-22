use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use http_body_util::BodyExt;
use hyper::body::{Body, Frame, SizeHint};

/// A body of which the start may have been read, or replaced, already.
pub(super) struct Resumed<B> {
    start: Option<Bytes>,
    rest: Option<B>,
}

impl<B> Resumed<B> {
    pub(super) fn untouched(body: B) -> Self {
        Self {
            start: None,
            rest: Some(body),
        }
    }

    pub(super) fn whole(body: Bytes) -> Self {
        Self {
            start: Some(body),
            rest: None,
        }
    }
}

impl<B> Resumed<B>
where
    B: Body<Data = Bytes> + Unpin,
{
    /// The body read to its end, when it is no longer than `limit` and ends
    /// `within` a time. What was read isn't lost otherwise.
    pub(super) async fn read_whole(
        self,
        limit: usize,
        within: Duration,
    ) -> Result<(Self, Option<Bytes>), B::Error> {
        let mut read = BytesMut::from(&*self.start.unwrap_or_default());
        let Some(mut rest) = self.rest else {
            let body = read.freeze();
            return Ok((Self::whole(body.clone()), Some(body)));
        };
        let too_late = tokio::time::sleep(within);
        tokio::pin!(too_late);
        while read.len() <= limit {
            let frame = tokio::select! {
                () = &mut too_late => break,
                frame = rest.frame() => frame,
            };
            match frame {
                None => {
                    let body = read.freeze();
                    return Ok((Self::whole(body.clone()), Some(body)));
                }
                Some(frame) => {
                    if let Ok(data) = frame?.into_data() {
                        read.extend_from_slice(&data);
                    }
                }
            }
        }
        let resumed = Self {
            start: Some(read.freeze()),
            rest: Some(rest),
        };
        Ok((resumed, None))
    }
}

impl<B> Body for Resumed<B>
where
    B: Body<Data = Bytes> + Unpin,
{
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        if let Some(start) = self.start.take()
            && !start.is_empty()
        {
            return Poll::Ready(Some(Ok(Frame::data(start))));
        }
        match &mut self.rest {
            Some(rest) => Pin::new(rest).poll_frame(context),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.start.as_ref().is_none_or(Bytes::is_empty)
            && self.rest.as_ref().is_none_or(Body::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        let start = self.start.as_ref().map_or(0, |start| start.len() as u64);
        let rest = self
            .rest
            .as_ref()
            .map_or_else(|| SizeHint::with_exact(0), Body::size_hint);
        let mut hint = SizeHint::new();
        hint.set_lower(rest.lower().saturating_add(start));
        if let Some(upper) = rest.upper().and_then(|upper| upper.checked_add(start)) {
            hint.set_upper(upper);
        }
        hint
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::Full;

    use super::*;

    const SOON: Duration = Duration::from_secs(1);

    #[tokio::test]
    async fn a_body_longer_than_the_limit_still_goes_on_whole() {
        for (limit, wanted) in [(5, Some("hello")), (4, None)] {
            let body = Resumed::untouched(Full::new(Bytes::from("hello")));
            let (resumed, whole) = body.read_whole(limit, SOON).await.unwrap();
            assert_eq!(whole.as_deref(), wanted.map(str::as_bytes));
            assert_eq!(resumed.size_hint().exact(), Some(5));
            assert_eq!(resumed.collect().await.unwrap().to_bytes(), "hello");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_that_never_ends_is_not_waited_for() {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        sender.send(Bytes::from("first")).unwrap();
        let body = Resumed::untouched(Endless(receiver));
        let (mut resumed, whole) = body.read_whole(100, SOON).await.unwrap();
        assert_eq!(whole, None);
        sender.send(Bytes::from("second")).unwrap();
        for wanted in ["first", "second"] {
            let frame = resumed.frame().await.unwrap().unwrap();
            assert_eq!(frame.into_data().unwrap(), wanted);
        }
    }

    struct Endless(tokio::sync::mpsc::UnboundedReceiver<Bytes>);

    impl Body for Endless {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
            self.0
                .poll_recv(context)
                .map(|data| data.map(|data| Ok(Frame::data(data))))
        }
    }
}
