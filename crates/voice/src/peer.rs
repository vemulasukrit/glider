//! One end of a WebRTC call: our sound goes out as Opus, 20 ms at a time. What comes back as sound is thrown
//! away, the words come over the `Wire`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use ropus::{Application, Channels, Encoder};
use rtc::media::Sample;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_OPUS, MediaEngine};
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::timeout;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::MediaStreamTrack;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_remote::TrackRemote;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCIceCandidateInit, RTCIceGatheringState,
    RTCPeerConnectionState, RTCSessionDescription, Registry, SettingEngineBuilder,
};

use crate::faster::PACKET;

/// One end of a call.
#[async_trait]
pub trait Peer: Send + Sync {
    fn offer(&self) -> String;
    /// Returns when sound can flow.
    async fn connect(&self, answer: &str) -> Result<()>;
    /// 20 ms, 16 kHz, one channel. Never waits. Must be called every 20 ms, with silence if there is nothing.
    fn send(&self, sound: &[i16; 320]);
    /// The other side is gone.
    fn is_over(&self) -> bool;
    fn close(&self);
}

#[async_trait]
pub trait Peers: Send + Sync {
    /// Makes one that is ready to dial, with its network addresses already collected.
    async fn prepare(&self) -> Result<Arc<dyn Peer>>;
}

/// The number that stands for Opus in the call.
const OPUS: u8 = 111;
const GATHER: Duration = Duration::from_secs(5);
/// How long to go on knocking. The library gives up after 1.4 s, before a slow Wi-Fi has answered.
const KNOCK_EVERY: Duration = Duration::from_millis(200);
const KNOCKS: u16 = 50;

/// Real calls, by UDP or, where a network blocks that, by TCP.
pub(crate) struct Network {
    pub addresses: Vec<&'static str>,
}

impl Default for Network {
    fn default() -> Self {
        Network { addresses: vec!["0.0.0.0:0", "[::]:0"] }
    }
}

#[async_trait]
impl Peers for Network {
    async fn prepare(&self) -> Result<Arc<dyn Peer>> {
        Ok(Arc::new(Line::new(self.addresses.clone()).await?))
    }
}

#[derive(Default)]
struct Events {
    gathered: Notify,
    over: watch::Sender<bool>,
}

#[async_trait]
impl PeerConnectionEventHandler for Events {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.gathered.notify_one();
        }
    }
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        if matches!(state, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) {
            self.over.send_replace(true);
        }
    }
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        // Only the one we opened ourselves is wanted.
        _ = channel.close().await;
    }
    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        // Its sound is not wanted, but it must be fetched or it would pile up.
        tokio::spawn(async move { while track.poll().await.is_some() {} });
    }
}

/// A connection that hangs up when it is dropped: at the end of a call, and also when preparing one fails or
/// is given up half way. Without that its network ports and tasks would stay for ever.
struct Open {
    connection: Arc<dyn PeerConnection>,
    rt: Handle,
}

impl Open {
    fn close(&self) {
        let connection = self.connection.clone();
        // An error on the way leaves the library before it lets the ports go. The next try gets there.
        self.rt.spawn(async move {
            for _ in 0..5 {
                if connection.close().await.is_ok() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.close();
    }
}

struct Line {
    offer: String,
    connection: Open,
    /// True once the channel for messages is open: from then on sound arrives.
    open: watch::Receiver<bool>,
    over: watch::Receiver<bool>,
    packets: mpsc::UnboundedSender<[i16; PACKET]>,
}

impl Line {
    async fn new(addresses: Vec<&'static str>) -> Result<Line> {
        let codec = RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.into(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
            rtcp_feedback: Vec::new(),
        };
        let mut media = MediaEngine::default();
        media.register_codec(RTCRtpCodecParameters { rtp_codec: codec.clone(), payload_type: OPUS }, RtpCodecKind::Audio)?;
        let registry = register_default_interceptors(Registry::new(), &mut media)?;
        let events = Arc::new(Events::default());
        let over = events.over.subscribe();
        let builder = PeerConnectionBuilder::new()
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            // Searching the local network for names would make Windows' firewall ask the user, and
            // dim the whole screen for it. We only ever talk to one known server.
            .with_setting_engine(
                SettingEngineBuilder::new()
                    .with_ice_connection_attempts(Some(KNOCK_EVERY), Some(KNOCKS))
                    .with_multicast_dns_mode(rtc::ice::mdns::MulticastDnsMode::Disabled)
                    .build(),
            )
            .with_handler(events.clone())
            .with_udp_addrs(addresses.clone())
            .with_tcp_addrs(addresses);
        // The library opens the ports before it hands the connection over. Given up in between, nobody would hang up.
        // So this step always runs to its end, and what nobody waits for any more is dropped there, which hangs up.
        let open = tokio::spawn(async move {
            let connection: Arc<dyn PeerConnection> = Arc::new(builder.build().await?);
            anyhow::Ok(Open { connection, rt: Handle::current() })
        })
        .await??;
        // From here on every way out hangs up.
        let connection = &open.connection;
        let (track, ssrc) = track(codec)?;
        connection.add_track(track.clone()).await?;
        let channel = connection.create_data_channel("oai-events", None).await?;
        let (tell, is_open) = watch::channel(false);
        tokio::spawn(watch_channel(channel, tell));
        connection.set_local_description(connection.create_offer(None).await?).await?;
        timeout(GATHER, events.gathered.notified()).await.context("no network address was found")?;
        let offer = connection.local_description().await.context("the call has no offer")?.sdp;
        let (packets, from) = mpsc::unbounded_channel();
        tokio::spawn(send_all(from, track, ssrc, over.clone()));
        Ok(Line { offer, connection: open, open: is_open, over, packets })
    }
}

fn track(codec: RTCRtpCodec) -> Result<(Arc<TrackLocalStaticSample>, u32)> {
    // Any number will do, it only has to differ from the other side's.
    let ssrc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.subsec_nanos() | 1);
    let coding = RTCRtpEncodingParameters {
        rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
        codec,
        active: true,
        ..Default::default()
    };
    let track = MediaStreamTrack::new("glider".into(), "audio".into(), "microphone".into(), RtpCodecKind::Audio, vec![coding]);
    Ok((Arc::new(TrackLocalStaticSample::new(Instant::now(), track)?), ssrc))
}

async fn watch_channel(channel: Arc<dyn DataChannel>, tell: watch::Sender<bool>) {
    while let Some(event) = channel.poll().await {
        match event {
            DataChannelEvent::OnOpen => _ = tell.send_replace(true),
            DataChannelEvent::OnClosing | DataChannelEvent::OnClose | DataChannelEvent::OnError => break,
            _ => {}
        }
    }
    tell.send_replace(false);
}

/// Packs the sound and sends it. Each packet counts as 20 ms, whenever it really left.
async fn send_all(mut from: mpsc::UnboundedReceiver<[i16; PACKET]>, track: Arc<TrackLocalStaticSample>, ssrc: u32, over: watch::Receiver<bool>) {
    let Ok(mut encoder) = Encoder::builder(16_000, Channels::Mono, Application::Voip).build() else { return };
    let mut packet = [0; 1275];
    while let Some(sound) = from.recv().await {
        if *over.borrow() {
            return;
        }
        let Ok(len) = encoder.encode(&sound, &mut packet) else { continue };
        // The library cuts fractions of a sample off. One nanosecond more keeps every packet whole.
        let duration = Duration::from_millis(20) + Duration::from_nanos(1);
        let sample = Sample { data: packet[..len].to_vec().into(), duration, ..Sample::new(Instant::now()) };
        // A packet that does not get out is lost, as in any call. A dead line is noticed elsewhere.
        _ = track.write_sample(ssrc, OPUS, &sample, &[]).await;
    }
}

#[async_trait]
impl Peer for Line {
    fn offer(&self) -> String {
        self.offer.clone()
    }

    async fn connect(&self, answer: &str) -> Result<()> {
        let answer = RTCSessionDescription::answer(answer.to_string())?;
        let known = answer.unmarshal()?;
        // The library dials TCP only for addresses that are handed over one by one.
        let addresses: Vec<String> = known
            .media_descriptions
            .iter()
            .flat_map(|m| &m.attributes)
            .filter(|a| a.key == "candidate")
            .filter_map(|a| a.value.clone())
            .take(32)
            .collect();
        self.connection.connection.set_remote_description(answer).await?;
        for a in addresses {
            self.connection.connection.add_ice_candidate(RTCIceCandidateInit { candidate: format!("candidate:{a}"), ..Default::default() }).await?;
        }
        let (mut open, mut over) = (self.open.clone(), self.over.clone());
        tokio::select! {
            o = open.wait_for(|o| *o) => o.map(|_| ()).map_err(|_| anyhow!("the call was closed")),
            _ = over.wait_for(|o| *o) => bail!("the network did not let the call through"),
        }
    }

    fn send(&self, sound: &[i16; PACKET]) {
        _ = self.packets.send(*sound);
    }

    fn is_over(&self) -> bool {
        *self.over.borrow() || !*self.open.borrow()
    }

    fn close(&self) {
        self.connection.close();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use ropus::{DecodeMode, Decoder};
    use webrtc::media_stream::track_remote::TrackRemoteEvent;

    use super::*;

    /// The other end of the call, as OpenAI would be: takes the offer, gives an answer, writes down the sound.
    #[derive(Default)]
    struct Other {
        gathered: Notify,
        heard: Arc<Mutex<Vec<i16>>>,
    }

    #[async_trait]
    impl PeerConnectionEventHandler for Other {
        async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
            if state == RTCIceGatheringState::Complete {
                self.gathered.notify_one();
            }
        }
        async fn on_track(&self, track: Arc<dyn TrackRemote>) {
            let heard = self.heard.clone();
            tokio::spawn(async move {
                let mut decoder = Decoder::new(16_000, Channels::Mono).unwrap();
                let mut pcm = [0i16; PACKET * 6];
                while let Some(event) = track.poll().await {
                    if let TrackRemoteEvent::OnRtpPacket(p) = event {
                        let n = decoder.decode(&p.payload, &mut pcm, DecodeMode::Normal).unwrap();
                        heard.lock().unwrap().extend(&pcm[..n]);
                    }
                }
            });
        }
    }

    /// The port of a call that never came to be is free again. Here nobody waits for it any more, right after its
    /// port was opened. An error in one of the later steps leaves by the same door.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_that_is_given_up_half_way_hangs_up() {
        let is_taken = |a: &str| std::net::UdpSocket::bind(a).is_err() || std::net::TcpListener::bind(a).is_err();
        // Windows keeps whole blocks of ports for itself, for TCP only. A port from there would never look free.
        let address = std::iter::repeat_with(|| std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string())
            .find(|a| !is_taken(a))
            .unwrap();
        let address: &'static str = Box::leak(address.into_boxed_str());
        let taken = || is_taken(address);
        let mut preparing = Box::pin(Line::new(vec![address]));
        std::future::poll_fn(|cx| {
            // On a busy PC it may be ready before anybody looked. Then giving up means dropping the finished one.
            let is_ready = preparing.as_mut().poll(cx).is_ready();
            if is_ready || taken() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
        })
        .await;
        drop(preparing);
        let began = Instant::now();
        while taken() {
            assert!(began.elapsed() < Duration::from_secs(20), "the call still holds its port");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Two ends inside this program, only over 127.0.0.1. Nothing leaves the PC.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sound_gets_through_a_real_call() {
        let peer = Network { addresses: vec!["127.0.0.1:0"] }.prepare().await.unwrap();
        assert!(peer.is_over(), "not open yet");
        let mut media = MediaEngine::default();
        media.register_default_codecs().unwrap();
        let events = Arc::new(Other::default());
        let other = PeerConnectionBuilder::new()
            .with_media_engine(media)
            .with_handler(events.clone())
            // Without this every new build of the tests makes the firewall ask on the owner's screen.
            .with_setting_engine(SettingEngineBuilder::new().with_multicast_dns_mode(rtc::ice::mdns::MulticastDnsMode::Disabled).build())
            .with_udp_addrs(vec!["127.0.0.1:0"])
            .build()
            .await
            .unwrap();
        other.set_remote_description(RTCSessionDescription::offer(peer.offer()).unwrap()).await.unwrap();
        other.set_local_description(other.create_answer(None).await.unwrap()).await.unwrap();
        events.gathered.notified().await;
        let answer = other.local_description().await.unwrap().sdp;
        timeout(Duration::from_secs(20), peer.connect(&answer)).await.unwrap().unwrap();
        assert!(!peer.is_over());

        // One second of a tone of 400 Hz.
        for n in 0..50 {
            let tone = std::array::from_fn(|i| (((n * PACKET + i) as f32 / 16_000.0 * 400.0 * std::f32::consts::TAU).sin() * 9_000.0) as i16);
            peer.send(&tone);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let heard = events.heard.lock().unwrap().clone();
        assert!((13_000..=16_640).contains(&heard.len()), "{} samples", heard.len());
        let rest = &heard[heard.len() / 2..];
        let ups = rest.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f32 * 16_000.0 / rest.len() as f32;
        assert!((ups - 400.0).abs() < 15.0, "{ups} Hz");
        peer.close();
        for _ in 0..100 {
            if peer.is_over() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it did not close");
    }
}
