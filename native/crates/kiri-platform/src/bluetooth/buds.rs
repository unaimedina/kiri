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

    /// Levels as text: left, right and case, with `+` while charging and `?` when unknown.
    fn show(battery: &BudsBattery) -> String {
        [&battery.left, &battery.right, &battery.case]
            .map(|level| match level {
                Some(BudLevel { level, charging }) => {
                    format!("{level}{}", if *charging { "+" } else { "" })
                }
                None => "?".to_owned(),
            })
            .join(" ")
    }

    #[test]
    fn a_model_is_a_vendor_and_a_product() {
        let id = |tail: &str| format!("BTHENUM\\{{0000111E-0000-1000-8000-00805F9B34FB}}{tail}");
        for (tail, expected) in [
            (
                "_VID&0001004C_PID&2013\\8&2B&0",
                Some((APPLE_VENDOR, 0x2013)),
            ),
            (
                "_vid&0002054c_pid&0df0\\8&2b&0",
                Some((0x0002_054C, 0x0DF0)),
            ),
            ("_LOCALMFG&0002\\8&2B&0", None),
            // Without who assigned the vendor.
            ("_VID&004C_PID&2013", None),
            // Cut short.
            ("_VID&0001004C_PID&201", None),
            ("_VID&0001004C", None),
            // A sign is no digit.
            ("_VID&0001004C_PID&+013", None),
        ] {
            assert_eq!(vendor_product(&id(tail)), expected, "{tail}");
        }
    }

    // ---- Apple: kind, length, and in the pairing message: 1, model, status, buds, case ----

    /// A pairing message of the third AirPods. The rest of a real one is encrypted.
    fn airpods(status: u8, buds: u8, case: u8) -> Vec<u8> {
        let mut message = vec![0xEE; 2 + 25];
        message[..8].copy_from_slice(&[7, 25, 1, 0x13, 0x20, status, buds, case]);
        message
    }

    #[test]
    fn the_bud_that_talks_comes_first() {
        // The bit 5 of the status says that it is the left one. In the case byte, the upper half
        // tells what is charging: the one that talks, the other one and the case.
        for (status, buds, case, expected) in [
            (0x0B, 0x7A, 0x26, "70+ 100 60"),
            (0x2B, 0x7A, 0x26, "100 70+ 60"),
            (0x2B, 0x35, 0x53, "50+ 30 30+"),
            (0x01, 0x00, 0x00, "0 0 0"),
            // F is unknown, and B would be 110 %.
            (0x01, 0x4F, 0x0F, "40 ? ?"),
            (0x21, 0xB4, 0x7F, "40+ ? ?"),
        ] {
            let (model, battery) = apple_battery(&airpods(status, buds, case)).unwrap();
            assert_eq!(model, 0x2013);
            assert_eq!(
                show(&battery),
                expected,
                "{status:02X} {buds:02X} {case:02X}"
            );
        }
    }

    #[test]
    fn a_broadcast_can_have_other_messages() {
        let handoff = [0x0C, 3, 0x51, 0x07, 0x19];
        let both = [&handoff[..], &airpods(0x20, 0x68, 0x02)].concat();
        let (_, battery) = apple_battery(&both).unwrap();
        assert_eq!(show(&battery), "80 60 20");

        let whole = airpods(0x20, 0x68, 0x02);
        // One byte less, both as sent and as announced.
        let mut shorter = whole[..26].to_vec();
        let cut = apple_battery(&shorter);
        shorter[1] = 24;
        for nothing in [
            cut,
            apple_battery(&shorter),
            apple_battery(&handoff),
            apple_battery(&[7]),
            apple_battery(&[]),
        ] {
            assert_eq!(nothing, None);
        }
    }

    // ---- Fast Pair: group, code, length in two bytes ----

    #[test]
    fn fast_pair_tells_each_change() {
        let address = [3, 2, 0, 6, 0x5A, 0x11, 0x22, 0x33, 0x44, 0x55];
        let in_case = [3, 3, 0, 3, 0x80 | 60, 45, 0xFF];
        let taken_out = [3, 3, 0, 3, 61, 46, 25];
        let after = |received: &[&[u8]]| {
            let battery = fast_pair_battery(&received.concat())?;
            Some(show(&battery))
        };
        assert_eq!(after(&[&address]), None);
        assert_eq!(after(&[&address, &in_case]).unwrap(), "60+ 45 ?");
        assert_eq!(
            after(&[&in_case, &address, &taken_out]).unwrap(),
            "61 46 25"
        );
        // The rest of the last one hasn't arrived.
        assert_eq!(after(&[&in_case, &taken_out[..6]]).unwrap(), "60+ 45 ?");
        assert_eq!(after(&[&in_case[..3]]), None);
        assert_eq!(after(&[]), None);
        // Out of range, and too short for three levels.
        assert_eq!(after(&[&[3, 3, 0, 3, 100, 101, 0x80]]).unwrap(), "100 ? 0+");
        assert_eq!(after(&[&[3, 3, 0, 2, 50, 50]]), None);
    }

    // ---- Galaxy Buds: start, size in two bytes, id, payload, checksum, end ----

    fn galaxy(id: u8, payload: &[u8]) -> Vec<u8> {
        let mut message = vec![0xFD, payload.len() as u8 + 3, 0, id];
        message.extend(payload);
        message.extend([0x5C, 0xA3, 0xDD]);
        message
    }

    /// A short status: version, left, right, two of no interest, places, case.
    fn galaxy_shows(left: u8, right: u8, places: u8, case: u8) -> String {
        let message = galaxy(0x60, &[8, left, right, 2, 1, places, case]);
        show(&galaxy_battery(&message).unwrap())
    }

    #[test]
    fn the_case_of_the_galaxy_buds_talks_through_them() {
        assert_eq!(galaxy_shows(33, 92, 0x34, 47), "33 92 47");
        assert_eq!(galaxy_shows(33, 92, 0x14, 47), "33 92 47");
        // Both worn, or in a pocket.
        assert_eq!(galaxy_shows(33, 92, 0x12, 47), "33 92 ?");
        // The left one is off.
        assert_eq!(galaxy_shows(0, 58, 0x04, 21), "? 58 21");
        // An empty case doesn't tell its level.
        assert_eq!(galaxy_shows(33, 92, 0x44, 0), "33 92 ?");
        assert_eq!(galaxy_shows(33, 200, 0x33, 101), "33 ? ?");
    }

    #[test]
    fn the_last_galaxy_status_counts() {
        // The long status has one byte more before the levels.
        let mut long = galaxy(0x61, &[8, 1, 18, 19, 2, 1, 0x33, 74, 9, 9, 9]);
        // Flags, which are not part of the size.
        long[2] |= 0x10;
        assert_eq!(show(&galaxy_battery(&long).unwrap()), "18 19 74");
        let short = galaxy(0x60, &[8, 17, 16, 2, 1, 0x11, 74]);
        let other = galaxy(0x77, &[1]);
        let noise = [0xAA, 0xDD, 0x00];
        let stream = [&noise[..], &long, &noise, &short, &other, &short[..5]].concat();
        assert_eq!(show(&galaxy_battery(&stream).unwrap()), "17 16 ?");
    }

    #[test]
    fn the_first_galaxy_buds_have_another_format() {
        let mut message = vec![0xFE, 0, 8, 0x60, 3, 39, 97, 1, 0, 0x5C, 0xA3, 0xEE];
        assert_eq!(show(&galaxy_battery(&message).unwrap()), "39 97 ?");
        // With the end of the new one.
        *message.last_mut().unwrap() = 0xDD;
        assert_eq!(galaxy_battery(&message), None);
    }

    #[test]
    fn what_is_no_galaxy_status_tells_nothing() {
        let whole = galaxy(0x60, &[8, 33, 92, 2, 1, 0x34, 47]);
        for message in [
            whole[..whole.len() - 1].to_vec(),
            galaxy(0x60, &[8, 33]),
            galaxy(0x60, &[8, 33, 92, 2, 1]),
            galaxy(0x61, &[]),
            galaxy(0x42, &[33, 92, 0x34, 47]),
            // Too small to have an id and a checksum.
            vec![0xFD, 0, 0, 0xDD],
            vec![0xFD, 1, 0, 0x60, 0xDD],
            Vec::new(),
        ] {
            assert_eq!(galaxy_battery(&message), None, "{message:02X?}");
        }
    }

    #[test]
    fn anything_can_be_received() {
        // Pieces of real messages in every order, cut anywhere.
        let pieces: [&[u8]; 9] = [
            &[0xFD],
            &[0xFE, 0],
            &[4, 0, 0x60],
            &[0x61, 0xFF],
            &[0xDD, 0xEE],
            &[7, 25],
            &[3, 3, 0],
            &[3, 0x80],
            &[0xFF; 30],
        ];
        for mut order in 0..pieces.len().pow(5) {
            let mut received = Vec::new();
            for _ in 0..5 {
                received.extend(pieces[order % pieces.len()]);
                order /= pieces.len();
            }
            // They may find something, but have to end.
            let _ = apple_battery(&received);
            let _ = fast_pair_battery(&received);
            let _ = galaxy_battery(&received);
        }
    }

    #[test]
    fn the_serial_port_is_only_opened_on_galaxy_buds() {
        let count = |name| channels(name).len();
        assert_eq!(count("WF-C700N"), 2);
        assert_eq!(count("Galaxy Watch7"), 2);
        let all: Vec<GUID> = channels("GALAXY BUDS Live de Marta")
            .iter()
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(all, [FAST_PAIR, GALAXY, GALAXY_SERIAL, GALAXY_FIRST]);
    }
}
