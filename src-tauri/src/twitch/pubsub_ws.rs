//! One Twitch PubSub WebSocket as a tokio task. Shared by the channel tracker
//! and the user PubSub. The caller gets a sender for outgoing text frames;
//! dropping it closes the socket (and no `Closed` event is reported then,
//! because the caller already forgot this socket).

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone, PartialEq)]
pub enum SocketEvent {
    Open,
    Text(String),
    Error(String),
    Closed,
}

pub fn spawn<F>(url: String, on_event: F) -> mpsc::UnboundedSender<String>
where
    F: Fn(SocketEvent) + Send + 'static,
{
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        let mut ws = match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok((ws, _)) => ws,
            Err(err) => {
                on_event(SocketEvent::Error(err.to_string()));
                on_event(SocketEvent::Closed);
                return;
            }
        };
        on_event(SocketEvent::Open);
        loop {
            tokio::select! {
                outgoing = rx.recv() => match outgoing {
                    Some(text) => {
                        if let Err(err) = ws.send(Message::text(text)).await {
                            on_event(SocketEvent::Error(err.to_string()));
                        }
                    }
                    None => {
                        let _ = ws.close(None).await;
                        return;
                    }
                },
                incoming = ws.next() => match incoming {
                    Some(Ok(Message::Text(text))) => on_event(SocketEvent::Text(text.to_string())),
                    Some(Ok(Message::Binary(bytes))) => {
                        on_event(SocketEvent::Text(String::from_utf8_lossy(&bytes).into_owned()))
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        on_event(SocketEvent::Closed);
                        return;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        on_event(SocketEvent::Error(err.to_string()));
                        on_event(SocketEvent::Closed);
                        return;
                    }
                },
            }
        }
    });
    tx
}
