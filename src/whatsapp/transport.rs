use std::{
    io,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{Image, ImageFormat};
use image::{GrayImage, ImageEncoder, Luma};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};
use whatsapp_rust::{prelude::*, types::message::EditAttribute};

use super::policy::{command, unix_seconds};

const NETWORK_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
pub(crate) enum Link {
    #[default]
    Connecting,
    Qr(Arc<Image>, Instant),
    Ready(i64, Instant),
    LoggedOut,
    PairRequired,
    Failed,
}

pub(super) struct Request {
    pub(super) id: String,
    pub(super) body: String,
    pub(super) connection: Instant,
    pub(super) chat: Jid,
}

pub(super) struct Transport {
    bot: BotHandle,
    pub(super) link: watch::Receiver<Link>,
    pub(super) requests: mpsc::Receiver<Request>,
}

impl Transport {
    pub(super) async fn start(path: &Path, allow_qr: bool) -> io::Result<Self> {
        let path = path
            .to_str()
            .ok_or_else(|| io::Error::other("invalid WhatsApp store path"))?;
        let (link, state) = watch::channel(Link::Connecting);
        let (requests, input) = mpsc::channel(1);
        let store = SqliteStore::open(path)
            .await
            .map_err(|_| io::Error::other("open WhatsApp store"))?;
        let bot = Bot::builder()
            .with_backend(store)
            .skip_history_sync()
            .with_event_delivery(EventDelivery::Ordered { capacity: 16 })
            .on_event_for(
                &[
                    EventKind::Connected,
                    EventKind::Disconnected,
                    EventKind::LoggedOut,
                    EventKind::PairingQrCode,
                ],
                {
                    let link = link.clone();
                    move |event, client| {
                        let next = match event.as_ref() {
                            Event::Connected(_) => Link::Ready(unix_seconds(), Instant::now()),
                            Event::Disconnected(_) => Link::Connecting,
                            Event::LoggedOut(_) => Link::LoggedOut,
                            Event::PairingQrCode(qr) if allow_qr => match qr_image(&qr.code) {
                                Ok(image) => Link::Qr(image, Instant::now() + qr.timeout),
                                Err(_) => Link::Failed,
                            },
                            Event::PairingQrCode(_) => {
                                client.signal_shutdown_sync();
                                Link::PairRequired
                            }
                            _ => return std::future::ready(()),
                        };
                        link.send_replace(next);
                        std::future::ready(())
                    }
                },
            )
            .on_message(move |ctx| {
                if let Link::Ready(since, connection) = *link.borrow()
                    && let Some(request) = request(&ctx, since, connection)
                    && matches!(
                        requests.try_send(request),
                        Err(mpsc::error::TrySendError::Full(_))
                    )
                {
                    super::record("ingress_full");
                }
                std::future::ready(())
            })
            .build()
            .await
            .map_err(|_| io::Error::other("start WhatsApp session"))?
            .spawn();
        Ok(Self {
            bot,
            link: state,
            requests: input,
        })
    }

    pub(super) fn same_connection(&self, request: &Request) -> bool {
        let client = self.bot.client();
        matches!(*self.link.borrow(), Link::Ready(_, connection) if connection == request.connection)
            && client.is_socket_connected()
            && client.is_logged_in()
            && own_chat(&client, &request.chat)
    }

    pub(super) async fn reply(&self, request: &Request, text: String) -> io::Result<()> {
        if !self.same_connection(request) {
            return Err(io::Error::other("WhatsApp connection changed"));
        }
        timeout(
            NETWORK_WAIT,
            self.bot
                .client()
                .send_message(request.chat.clone(), wa::Message::text(text)),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "send WhatsApp reply"))?
        .map(|_| ())
        .map_err(|_| io::Error::other("send WhatsApp reply"))
    }

    pub(super) async fn stop(self, unlink: bool) -> bool {
        let released = self.bot.client().store_release();
        let confirmed = if unlink {
            timeout(NETWORK_WAIT, self.bot.client().logout())
                .await
                .is_ok_and(|report| {
                    matches!(report.deregistration, DeregistrationOutcome::Confirmed)
                })
        } else {
            false
        };
        if !timeout(NETWORK_WAIT, self.bot.shutdown())
            .await
            .is_ok_and(|report| report.shutdown.is_clean())
        {
            super::record("shutdown_incomplete");
        }
        if timeout(NETWORK_WAIT, released.wait()).await.is_err() {
            super::record("store_release_timeout");
        }
        confirmed
    }
}

fn own_chat(client: &Client, chat: &Jid) -> bool {
    let chat = chat.to_non_ad();
    [client.lid(), client.pn()]
        .into_iter()
        .flatten()
        .any(|own| own.to_non_ad() == chat)
}

fn request(ctx: &MessageContext, since: i64, connection: Instant) -> Option<Request> {
    let own = [ctx.client.pn(), ctx.client.lid()];
    let body = admitted_text(
        &ctx.info,
        &ctx.message,
        &own,
        ctx.ephemeral_expiration,
        since,
        unix_seconds(),
    )?;
    Some(Request {
        body: body.to_owned(),
        id: ctx.info.id.as_str().to_owned(),
        connection,
        chat: ctx.info.source.chat.to_non_ad(),
    })
}

fn admitted_text<'a>(
    info: &MessageInfo,
    message: &'a wa::Message,
    own: &[Option<Jid>; 2],
    ephemeral_expiration: Option<u32>,
    since: i64,
    now: i64,
) -> Option<&'a str> {
    let belongs_to_account = |jid: &Jid| {
        let jid = jid.to_non_ad();
        own.iter()
            .flatten()
            .any(|identity| identity.to_non_ad() == jid)
    };
    if !info.source.is_from_me
        || info.source.is_group
        || info.is_status_stanza
        || info.is_offline
        || info.unavailable_request_id.is_some()
        || info.edit != EditAttribute::Empty
        || ephemeral_expiration.is_some_and(|ttl| ttl != 0)
        || !belongs_to_account(&info.source.chat)
        || !belongs_to_account(&info.source.sender)
        || message.is_forwarded()
    {
        return None;
    }
    // Inspect only top-level text, never the quoted payload or an attachment caption.
    let text = message
        .conversation
        .as_deref()
        .or(message.extended_text_message.text.as_deref())?;
    command(text, info.timestamp.as_secs(), since, now)
}

fn qr_image(code: &str) -> io::Result<Arc<Image>> {
    let qr = qrcode::QrCode::new(code).map_err(io::Error::other)?;
    let modules = qr.to_colors();
    let width = qr.width();
    let size = u32::try_from((width + 8) * 4).map_err(io::Error::other)?;
    let image = GrayImage::from_fn(size, size, |x, y| {
        let column = (x as usize / 4).checked_sub(4);
        let row = (y as usize / 4).checked_sub(4);
        let black = column.zip(row).is_some_and(|(x, y)| {
            x < width && y < width && modules[y * width + x] == qrcode::Color::Dark
        });
        Luma([if black { 0 } else { 255 }])
    });
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(image.as_raw(), size, size, image::ExtendedColorType::L8)
        .map_err(io::Error::other)?;
    Ok(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatsapp_envelope_must_be_new_unforwarded_text_in_the_linked_accounts_self_chat() {
        let phone: Jid = "12025550100@s.whatsapp.net".parse().unwrap();
        let lid: Jid = "100000000001@lid".parse().unwrap();
        let own = [Some(phone.clone()), Some(lid.clone())];
        let info = MessageInfo {
            timestamp: whatsapp_rust::time::Timestamp::from_secs(102).unwrap(),
            source: whatsapp_rust::types::message::MessageSource {
                chat: phone,
                sender: lid,
                is_from_me: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let message = wa::Message::text("/angelos check fixtures");
        let accept = |info: &MessageInfo, expiration| {
            admitted_text(info, &message, &own, expiration, 100, 103)
        };
        assert_eq!(accept(&info, None), Some("check fixtures"));
        assert!(admitted_text(&info, &message, &own, None, 103, 104).is_none());
        let after_reconnect = MessageInfo {
            timestamp: whatsapp_rust::time::Timestamp::from_secs(104).unwrap(),
            ..info.clone()
        };
        assert_eq!(
            admitted_text(&after_reconnect, &message, &own, None, 103, 104),
            Some("check fixtures")
        );
        assert!(accept(&info, Some(3600)).is_none());
        let mut unrelated = info.clone();
        unrelated.source.chat = "12025550101@s.whatsapp.net".parse().unwrap();
        assert!(accept(&unrelated, None).is_none());
        unrelated.source.chat = info.source.chat.clone();
        unrelated.source.sender = "12025550101@s.whatsapp.net".parse().unwrap();
        assert!(accept(&unrelated, None).is_none());
        let mut replay = info.clone();
        replay.is_offline = true;
        assert!(accept(&replay, None).is_none());
        replay.is_offline = false;
        replay.unavailable_request_id = Some("synthetic-recovery".to_owned());
        assert!(accept(&replay, None).is_none());
        let mut edit = info.clone();
        edit.edit = EditAttribute::MessageEdit;
        assert!(accept(&edit, None).is_none());
        let mut context = wa::ContextInfo::default();
        context.is_forwarded = Some(true);
        let forwarded = wa::Message::text_with_context("/angelos forwarded", context);
        assert!(admitted_text(&info, &forwarded, &own, None, 100, 103).is_none());
    }
}
