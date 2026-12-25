//! Battery of each earbud and their case. Windows only knows one level for the whole set.
//!
//! Apple and Beats broadcast it over Bluetooth LE. The others tell it by themselves when a
//! channel to them opens: nothing is ever sent.

use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{Ref, Result, GUID, HSTRING};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
    BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::Rfcomm::{RfcommDeviceService, RfcommServiceId};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothDevice};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Sockets::{SocketProtectionLevel, StreamSocket};
use windows::Storage::Streams::{DataReader, InputStreamOptions};

use crate::types::{BudLevel, BudsBattery};

/// Apple in the ids of Windows: its company id, from the list of the Bluetooth SIG.
pub const APPLE_VENDOR: u32 = 0x0001_004C;

/// The hexadecimal number of `digits` digits after the first `marker`.
fn hex_after(text: &str, marker: &str, digits: usize) -> Option<u32> {
    let start = text.find(marker)? + marker.len();
    let number = text.get(start..start + digits)?;
    // `from_str_radix` would also take a sign.
    if !number.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(number, 16).ok()
}

/// The vendor (with who assigned its id in the high word) and product in a device instance id.
pub fn vendor_product(instance_id: &str) -> Option<(u32, u16)> {
    let id = instance_id.to_ascii_uppercase();
    let vendor = hex_after(&id, "VID&", 8)?;
    let product = hex_after(&id, "_PID&", 4)?;
    Some((vendor, u16::try_from(product).ok()?))
}

fn percent(level: u8, charging: bool) -> Option<BudLevel> {
    (level <= 100).then_some(BudLevel { level, charging })
}

/// Splits the first `N` bytes off.
fn take<const N: usize>(bytes: &[u8]) -> Option<([u8; N], &[u8])> {
    bytes.split_first_chunk().map(|(head, rest)| (*head, rest))
}

// ---- Apple and Beats ----

/// The model and battery in what a set broadcasts (the data after the company id).
fn apple_battery(mut data: &[u8]) -> Option<(u16, BudsBattery)> {
    const PAIRING: u8 = 0x07;
    const LENGTH: usize = 25;
    while let Some(([kind, length], rest)) = take(data) {
        let (body, next) = rest.split_at_checked(length.into())?;
        // Some compatible earbuds send a shorter one, without levels.
        if kind == PAIRING && body.len() >= LENGTH {
            let model = u16::from_le_bytes([body[1], body[2]]);
            return Some((model, apple_levels(body[3], body[4], body[5])));
        }
        data = next;
    }
    None
}

fn apple_levels(status: u8, buds: u8, case: u8) -> BudsBattery {
    // In tens of percent, up to 10; the rest means unknown.
    let level = |tens: u8, charging: u8| percent(tens * 10, case & charging != 0);
    let sender = level(buds & 0xF, 0x10);
    let other = level(buds >> 4, 0x20);
    let left_sends = status & 0x20 != 0;
    let (left, right) = if left_sends {
        (sender, other)
    } else {
        (other, sender)
    };
    BudsBattery {
        left,
        right,
        case: level(case & 0xF, 0x40),
    }
}

/// The battery heard with the strongest signal, which is the set nearby.
type Heard = Mutex<Option<(i16, BudsBattery)>>;

fn hear(
    event: &BluetoothLEAdvertisementReceivedEventArgs,
    model: u16,
    heard: &Heard,
) -> Result<()> {
    const COMPANY: u16 = 0x004C;
    /// Weaker signals come from someone else's earbuds.
    const NEAR_DBM: i16 = -72;
    let signal = event.RawSignalStrengthInDBm()?;
    if signal < NEAR_DBM {
        return Ok(());
    }
    for section in event.Advertisement()?.ManufacturerData()? {
        if section.CompanyId()? != COMPANY {
            continue;
        }
        let buffer = section.Data()?;
        let mut data = vec![0; buffer.Length()? as usize];
        DataReader::FromBuffer(&buffer)?.ReadBytes(&mut data)?;
        let Some((_, battery)) =
            apple_battery(&data).filter(|(found, battery)| *found == model && battery.is_split())
        else {
            continue;
        };
        let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        if heard.as_ref().is_none_or(|(best, _)| signal > *best) {
            *heard = Some((signal, battery));
        }
    }
    Ok(())
}

/// Listens to the broadcasts of a model for up to `wait`. Blocks.
pub fn read_apple(model: u16, wait: Duration) -> Option<BudsBattery> {
    /// Each bud broadcasts on its own: the nearest may not be the first.
    const EXTRA: Duration = Duration::from_millis(1200);
    let heard = Arc::new(Heard::default());
    let watcher = BluetoothLEAdvertisementWatcher::new().ok()?;
    watcher
        .SetScanningMode(BluetoothLEScanningMode::Passive)
        .ok()?;
    let listener = heard.clone();
    watcher
        .Received(&TypedEventHandler::new(
            move |_, event: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                let _ = hear(event.ok()?, model, &listener);
                Ok(())
            },
        ))
        .ok()?;
    watcher.Start().ok()?;
    let take = || heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let mut end = Instant::now() + wait;
    let mut found = false;
    while Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
        if !found && take().is_some() {
            found = true;
            end = end.min(Instant::now() + EXTRA);
        }
    }
    let _ = watcher.Stop();
    take().map(|(_, battery)| battery)
}

// ---- Google Fast Pair ----

const FAST_PAIR: GUID = GUID::from_u128(0xdf21fe2c_2515_4fdb_8886_f12c4d67927c);

/// The last battery update in what was received so far.
fn fast_pair_battery(mut data: &[u8]) -> Option<BudsBattery> {
    const BATTERY: [u8; 2] = [3, 3];
    let mut battery = None;
    while let Some(([group, code, high, low], rest)) = take(data) {
        let length = u16::from_be_bytes([high, low]);
        let Some((body, next)) = rest.split_at_checked(length.into()) else {
            break;
        };
        if let (BATTERY, Some((levels, _))) = ([group, code], take::<3>(body)) {
            let [left, right, case] = levels.map(|raw| percent(raw & 0x7F, raw & 0x80 != 0));
            battery = Some(BudsBattery { left, right, case });
        }
        data = next;
    }
    battery
}

// ---- Samsung Galaxy Buds ----

/// Buds2 and later. The id is Samsung's own, so it can be tried on any device.
const GALAXY: GUID = GUID::from_u128(0x2e73a4ad_332d_41fc_90e2_16bef06523f2);
/// Buds+, Live and Pro: the generic serial port, which other devices use for other things.
const GALAXY_SERIAL: GUID = GUID::from_u128(0x00001101_0000_1000_8000_00805f9b34fb);
/// The first Galaxy Buds. It ends in `fd`.
const GALAXY_FIRST: GUID = GUID::from_u128(0x00001102_0000_1000_8000_00805f9b34fd);

/// The levels in a status message, whose fields start at `at`.
fn galaxy_status(payload: &[u8], at: usize, first_model: bool) -> Option<BudsBattery> {
    let level = |offset: usize| payload.get(at + offset).copied();
    let (left, right) = (level(0)?, level(1)?);
    if first_model {
        return Some(BudsBattery {
            left: percent(left, false),
            right: percent(right, false),
            case: None,
        });
    }
    // Where each bud is: 0 disconnected, 3 and 4 in the case.
    let places = level(4)?;
    let (left_place, right_place) = (places >> 4, places & 0xF);
    let connected = |raw, place| (place != 0).then(|| percent(raw, false)).flatten();
    let in_case = [left_place, right_place]
        .iter()
        .any(|place| matches!(place, 3 | 4));
    Some(BudsBattery {
        left: connected(left, left_place),
        right: connected(right, right_place),
        // The case speaks through the buds in it: without any, its level is old.
        case: level(5)
            .filter(|raw| in_case && *raw > 0)
            .and_then(|raw| percent(raw, false)),
    })
}

/// A message at the start of `data`: its length, and its battery if it has one.
fn galaxy_message(data: &[u8]) -> Option<(usize, Option<BudsBattery>)> {
    let ([start, first, second], rest) = take(data)?;
    // The id, the payload and a checksum.
    let (first_model, size, end) = match start {
        0xFD => (false, u16::from_le_bytes([first, second]) & 0x3FF, 0xDD),
        0xFE => (true, second.into(), 0xEE),
        _ => return None,
    };
    let size = usize::from(size);
    if size < 3 || rest.get(size) != Some(&end) {
        return None;
    }
    let payload = &rest[1..size - 2];
    let battery = match rest[0] {
        0x60 => galaxy_status(payload, 1, first_model),
        // It also tells the type of the ear tips.
        0x61 => galaxy_status(payload, 2, first_model),
        _ => None,
    };
    Some((3 + size + 1, battery))
}

/// The last status in what was received so far.
fn galaxy_battery(mut data: &[u8]) -> Option<BudsBattery> {
    let mut last = None;
    while !data.is_empty() {
        let (length, battery) = galaxy_message(data).unwrap_or((1, None));
        last = battery.or(last);
        data = &data[length..];
    }
    last
}

// ---- Channels ----

type Parser = fn(&[u8]) -> Option<BudsBattery>;

/// Reads until both buds, or one and the case, are known. Closing the socket ends it.
fn converse(
    socket: &StreamSocket,
    service: &RfcommDeviceService,
    parse: Parser,
) -> Result<Option<BudsBattery>> {
    socket
        .ConnectWithProtectionLevelAsync(
            &service.ConnectionHostName()?,
            &service.ConnectionServiceName()?,
            SocketProtectionLevel::BluetoothEncryptionAllowNullAuthentication,
        )?
        .join()?;
    let reader = DataReader::CreateDataReader(&socket.InputStream()?)?;
    reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
    let mut received = Vec::new();
    loop {
        let count = reader.LoadAsync(512)?.join()? as usize;
        if count == 0 {
            return Ok(None);
        }
        let known = received.len();
        received.resize(known + count, 0);
        reader.ReadBytes(&mut received[known..])?;
        if let Some(battery) = parse(&received).filter(BudsBattery::is_split) {
            return Ok(Some(battery));
        }
    }
}

fn read_service(
    device: &BluetoothDevice,
    service: GUID,
    parse: Parser,
    wait: Duration,
) -> Result<Option<BudsBattery>> {
    let id = RfcommServiceId::FromUuid(service)?;
    // Asking the device itself can take very long.
    let services = device
        .GetRfcommServicesForIdWithCacheModeAsync(&id, BluetoothCacheMode::Cached)?
        .join()?
        .Services()?;
    if services.Size()? == 0 {
        return Ok(None);
    }
    let service = services.GetAt(0)?;
    let socket = StreamSocket::new()?;
    thread::scope(|scope| {
        let (done, finished) = channel::<()>();
        let watched = socket.clone();
        scope.spawn(move || {
            if finished.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                let _ = watched.Close();
            }
        });
        let battery = converse(&socket, &service, parse);
        drop(done);
        // At once: some earbuds only talk to one app at a time.
        let _ = socket.Close();
        battery
    })
}

/// Which channels to try, best first.
fn channels(name: &str) -> Vec<(GUID, Parser)> {
    let mut channels: Vec<(GUID, Parser)> =
        vec![(FAST_PAIR, fast_pair_battery), (GALAXY, galaxy_battery)];
    if name.to_lowercase().contains("galaxy buds") {
        channels.extend([GALAXY_SERIAL, GALAXY_FIRST].map(|id| (id, galaxy_battery as Parser)));
    }
    channels
}

/// Asks earbuds that aren't Apple's, waiting up to `wait` on each channel. `classic_id` is the
/// `Bluetooth#` id of the device. Blocks.
pub fn read_rfcomm_battery(classic_id: &str, name: &str, wait: Duration) -> Option<BudsBattery> {
    let device = BluetoothDevice::FromIdAsync(&HSTRING::from(classic_id))
        .and_then(|opening| opening.join())
        .ok()?;
    channels(name)
        .into_iter()
        .find_map(|(service, parse)| read_service(&device, service, parse, wait).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(level: u8) -> Option<BudLevel> {
        Some(BudLevel {
            level,
            charging: false,
        })
    }

    fn charging(level: u8) -> Option<BudLevel> {
        Some(BudLevel {
            level,
            charging: true,
        })
    }

    fn battery(
        left: Option<BudLevel>,
        right: Option<BudLevel>,
        case: Option<BudLevel>,
    ) -> BudsBattery {
        BudsBattery { left, right, case }
    }

    #[test]
    fn instance_ids_tell_vendor_and_product() {
        let airpods =
            "BTHENUM\\{0000110B-0000-1000-8000-00805F9B34FB}_VID&0001004C_PID&200E\\7&1E98";
        assert_eq!(vendor_product(airpods), Some((APPLE_VENDOR, 0x200E)));
        assert_eq!(
            vendor_product("bthenum\\{x}_vid&000105d6_pid&000a\\x"),
            Some((0x0001_05D6, 0x000A))
        );
        for id in [
            "BTHENUM\\DEV_E80F6884BD6E\\7&1E98",
            "BTHLE\\VID&0201_PID&200E",
            "x_VID&+001004C_PID&200E",
            "x_VID&0001004C_PID&20",
        ] {
            assert_eq!(vendor_product(id), None, "{id}");
        }
    }

    /// A whole pairing message, padded with what is encrypted.
    fn pairing(model: [u8; 2], status: u8, buds: u8, case: u8) -> Vec<u8> {
        let mut message = vec![0x07, 25, 0x01, model[0], model[1], status, buds, case];
        message.resize(27, 0);
        message
    }

    #[test]
    fn apple_levels_follow_the_bud_that_broadcasts() {
        assert_eq!(
            apple_battery(&pairing([0x0E, 0x20], 0x55, 0xA8, 0x45)),
            Some((0x200E, battery(level(100), level(80), charging(50))))
        );
        assert_eq!(
            apple_battery(&pairing([0x0E, 0x20], 0x75, 0x8A, 0x15)),
            Some((0x200E, battery(charging(100), level(80), level(50))))
        );
    }

    #[test]
    fn apple_levels_can_be_unknown() {
        let (model, found) = apple_battery(&pairing([0x14, 0x20], 0x55, 0xF6, 0x0F)).unwrap();
        assert_eq!(model, 0x2014);
        assert_eq!(found, battery(None, level(60), None));
        assert!(!found.is_split());
    }

    #[test]
    fn other_apple_messages_are_skipped() {
        let nearby = [0x10, 0x02, 0x0B, 0x1C];
        let message = [&nearby[..], &pairing([0x24, 0x20], 0x75, 0x99, 0x09)].concat();
        let all = battery(level(90), level(90), level(90));
        assert_eq!(apple_battery(&message), Some((0x2024, all)));
        let short = [
            0x07, 0x0F, 0x00, 0x14, 0x20, 0x3E, 0x78, 0x1D, 0x85, 0x57, 0xF0, 0xF5, 0xFF, 0xE4,
            0x33, 0x0A, 0x00,
        ];
        for nothing in [&nearby[..], &short, &[0x07, 0x19, 0x01, 0x0E], &[]] {
            assert_eq!(apple_battery(nothing), None);
        }
    }

    #[test]
    fn the_last_fast_pair_update_counts() {
        let model = [3, 1, 0, 3, 0xAA, 0xBB, 0xCC];
        let first = [3, 3, 0, 3, 0x57, 0xC1, 0x7F];
        let second = [3, 3, 0, 3, 0x57, 0x41, 0x28];
        let mut stream = [model, first].concat();
        let update = battery(level(87), charging(65), None);
        assert_eq!(fast_pair_battery(&stream), Some(update));
        stream.extend(second);
        assert_eq!(fast_pair_battery(&stream).unwrap().case, level(40));
        // Half an update adds nothing.
        stream.extend(&first[..5]);
        assert_eq!(fast_pair_battery(&stream).unwrap().case, level(40));
        assert_eq!(fast_pair_battery(&first[..5]), None);
        assert_eq!(fast_pair_battery(&model), None);
        let too_much = fast_pair_battery(&[3, 3, 0, 3, 101, 100, 0]).unwrap();
        assert_eq!(too_much, battery(None, level(100), level(0)));
    }

    fn galaxy(id: u8, payload: &[u8]) -> Vec<u8> {
        let size = payload.len() as u16 + 3;
        let [low, high] = size.to_le_bytes();
        // The upper bits of the size are flags.
        let head = [0xFD, low, high | 0x20, id];
        [&head, payload, &[0, 0, 0xDD]].concat()
    }

    #[test]
    fn galaxy_buds_in_the_case_tell_its_level() {
        let full = galaxy(0x61, &[13, 0, 76, 81, 1, 0, 0x13, 55, 0, 0]);
        let first = battery(level(76), level(81), level(55));
        assert_eq!(galaxy_battery(&full), Some(first));
        let worn = galaxy(0x60, &[13, 70, 80, 1, 0, 0x11, 55, 0]);
        let stream = [&[0x00, 0xDD], &full[..], &worn].concat();
        let last = battery(level(70), level(80), None);
        assert_eq!(galaxy_battery(&stream), Some(last));
        let alone = galaxy(0x60, &[13, 70, 0, 1, 0, 0x30, 40, 0]);
        assert_eq!(
            galaxy_battery(&alone),
            Some(battery(level(70), None, level(40)))
        );
        let silent_case = galaxy(0x60, &[13, 70, 80, 1, 0, 0x33, 0]);
        assert_eq!(galaxy_battery(&silent_case).unwrap().case, None);
    }

    #[test]
    fn the_first_galaxy_buds_only_tell_two_levels() {
        let message = [0xFE, 0, 9, 0x60, 0, 64, 72, 1, 0, 0x11, 0, 0, 0xEE];
        assert_eq!(
            galaxy_battery(&message),
            Some(battery(level(64), level(72), None))
        );
    }

    #[test]
    fn broken_galaxy_messages_are_ignored() {
        let mut cut = galaxy(0x60, &[13, 70, 80, 1, 0, 0x11, 55, 0]);
        cut.pop();
        for stream in [
            galaxy(0x40, &[1, 2, 3]),
            galaxy(0x60, &[13, 70]),
            cut,
            vec![0xFD, 0, 0, 0xDD],
            vec![0xFD, 2, 0, 0, 0, 0xDD],
        ] {
            assert_eq!(galaxy_battery(&stream), None);
        }
    }

    #[test]
    fn no_radio_noise_breaks_the_parsers() {
        let mut seed = 0x2545_F491_u32;
        for length in 0..600 {
            let noise: Vec<u8> = (0..length)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // Often a byte that means something.
                    [0xFD, 0xFE, 0x07, 0x03, 0x60, 0xDD, 0xEE, (seed >> 16) as u8]
                        [(seed >> 28) as usize % 8]
                })
                .collect();
            let _ = apple_battery(&noise);
            let _ = fast_pair_battery(&noise);
            let _ = galaxy_battery(&noise);
        }
    }

    #[test]
    fn generic_channels_are_only_for_galaxy_buds() {
        let ids = |name| -> Vec<GUID> { channels(name).into_iter().map(|(id, _)| id).collect() };
        assert_eq!(ids("Pixel Buds"), [FAST_PAIR, GALAXY]);
        assert_eq!(
            ids("Ana's Galaxy Buds+ (1A2B)"),
            [FAST_PAIR, GALAXY, GALAXY_SERIAL, GALAXY_FIRST]
        );
    }
}
