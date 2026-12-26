//! The board application. ESP-IDF owns startup, the scheduler and the BLE stack.
#![cfg_attr(not(test), no_std)]

#[cfg(not(test))]
mod codec;

use govee_h6076_core::{self as protocol, Frame, Reply, Session};

const COMMAND_TIMEOUT_MS: u32 = 2200;

trait Lamp {
    fn session(&mut self) -> &mut Session;
    fn random(&self) -> [u8; 17];
    fn exchange(&mut self, plain: Frame, timeout: u32) -> Option<Reply>;
    fn report(&self, on: bool);
}

fn power(lamp: &mut impl Lamp) -> Option<bool> {
    let Reply::Command(reply) = lamp.exchange(protocol::keep_alive(), COMMAND_TIMEOUT_MS)? else {
        return None;
    };
    match reply[2] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn probe(lamp: &mut impl Lamp, check_command: bool) -> Option<()> {
    while !lamp.session().is_ready() {
        let random = lamp.random();
        let (request, timeout) = lamp.session().next_handshake(&random)?;
        if lamp.exchange(request, timeout).is_none() {
            lamp.session().on_timeout();
        }
    }
    let original = power(lamp)?;
    lamp.report(original);
    if check_command {
        lamp.exchange(protocol::power(original), COMMAND_TIMEOUT_MS)?;
        if power(lamp)? != original {
            return None;
        }
    }
    Some(())
}

enum Open {
    Ready,
    Full,
    Failed,
}

trait Link: Lamp {
    fn connected(&self) -> bool;
    fn found(&self) -> bool;
    fn open(&mut self) -> Open;
    fn close(&mut self) -> bool;
    fn retry_delay(&self) {}
}

#[derive(Default)]
struct Pool {
    limit: Option<usize>,
    next: usize,
}

impl Pool {
    fn make_room(&mut self, links: &mut [impl Link], read: &[bool]) -> Option<()> {
        for _ in 0..links.len() {
            let i = self.next;
            self.next = (i + 1) % links.len();
            if read[i] && links[i].connected() {
                return links[i].close().then_some(());
            }
        }
        Some(())
    }

    fn poll(&mut self, links: &mut [impl Link], check_command: bool) -> Option<u32> {
        // Refresh existing sessions before lending their slots to waiting lamps.
        let mut read = [false; 4];
        for (i, link) in links.iter_mut().enumerate() {
            if link.connected() {
                if let Some(on) = power(link) {
                    link.report(on);
                    read[i] = true;
                } else if !link.close() {
                    return None;
                }
            }
        }
        for i in 0..links.len() {
            if read[i] || !links[i].found() {
                continue;
            }
            if self.limit == Some(active(links)) {
                self.make_room(links, &read)?;
            }
            let mut result = links[i].open();
            if matches!(result, Open::Full) && active(links) > 0 {
                self.limit = Some(active(links));
                self.make_room(links, &read)?;
                result = links[i].open();
            }
            // A failed connection or subscription can be retried before any command.
            if matches!(result, Open::Failed) {
                if !links[i].close() {
                    return None;
                }
                links[i].retry_delay();
                result = links[i].open();
            }
            if matches!(result, Open::Ready) && probe(&mut links[i], check_command).is_some() {
                read[i] = true;
            } else if !links[i].close() {
                return None;
            }
        }
        Some(read.iter().filter(|&&ok| ok).count() as u32)
    }
}

fn active(links: &[impl Link]) -> usize {
    links.iter().filter(|link| link.connected()).count()
}

#[cfg(not(test))]
mod board {
    use super::*;

    unsafe extern "C" {
        fn ble_scan(initial: bool) -> bool;
        fn ble_found(index: u32) -> bool;
        fn ble_open(index: u32) -> i32;
        fn ble_connected(index: u32) -> bool;
        fn ble_subscribe(index: u32) -> bool;
        fn ble_close(index: u32) -> bool;
        fn ble_send(index: u32, frame: *const Frame) -> bool;
        fn ble_recv(index: u32, frame: *mut Frame, timeout_ms: u32) -> bool;
        fn probe_time_ms() -> u32;
        fn report_power(index: u32, on: bool);
        fn report_round(reads: u32, connected: u32, total: u32);
        fn pause_ms(ms: u32);
        fn abort() -> !;
    }

    struct BoardLamp {
        index: u32,
        session: Session,
    }

    impl Lamp for BoardLamp {
        fn session(&mut self) -> &mut Session {
            &mut self.session
        }

        fn random(&self) -> [u8; 17] {
            codec::random()
        }

        fn report(&self, on: bool) {
            // SAFETY: The adapter receives only values, with the zero-based index from app_main.
            unsafe { report_power(self.index, on) }
        }

        fn exchange(&mut self, plain: Frame, timeout: u32) -> Option<Reply> {
            let mut wire = plain;
            if !self.session.encode(&mut wire, codec::aes).ok()? {
                return None;
            }
            // SAFETY: the queue adapters copy a whole frame without retaining pointers.
            unsafe {
                if !ble_send(self.index, &wire) {
                    return None;
                }
                let started = probe_time_ms();
                loop {
                    let elapsed = probe_time_ms().wrapping_sub(started);
                    if elapsed >= timeout || !ble_recv(self.index, &mut wire, timeout - elapsed) {
                        return None;
                    }
                    if let Ok(Some(reply)) = self.session.receive(&plain, &wire, codec::aes) {
                        return Some(reply);
                    }
                }
            }
        }
    }

    // SAFETY: The main task owns the sessions. Indices are bounded by the
    // static C target array, and no C operation retains a Rust pointer.
    impl Link for BoardLamp {
        fn connected(&self) -> bool {
            unsafe { ble_connected(self.index) }
        }
        fn found(&self) -> bool {
            unsafe { ble_found(self.index) }
        }
        fn open(&mut self) -> Open {
            self.session = Session::new(true);
            unsafe {
                match ble_open(self.index) {
                    1 => Open::Full,
                    0 if ble_subscribe(self.index) => Open::Ready,
                    _ => Open::Failed,
                }
            }
        }
        fn retry_delay(&self) {
            unsafe { pause_ms(300) }
        }
        fn close(&mut self) -> bool {
            self.session = Session::new(true);
            unsafe { ble_close(self.index) }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn run_lamps(count: u32, continuous: bool, check_command: bool) -> u32 {
        let mut sessions: [BoardLamp; 4] = core::array::from_fn(|i| BoardLamp {
            index: i as u32,
            session: Session::new(true),
        });
        let links = &mut sessions[..count as usize];
        let mut pool = Pool::default();
        let mut initial = true;
        let mut rounds = 0;
        loop {
            // SAFETY: Only this task scans, connects or disconnects.
            unsafe {
                if active(links) < links.len() && !ble_scan(initial) {
                    return 0;
                }
                initial = false;
                let Some(read) = pool.poll(links, check_command) else {
                    return 0;
                };
                report_round(read, active(links) as u32, count);
                if !continuous {
                    rounds += 1;
                    if rounds == 4 {
                        for link in links.iter_mut() {
                            if !link.close() {
                                return 0;
                            }
                        }
                        return read;
                    }
                    if rounds == 2 && active(links) == links.len() && !links[0].close() {
                        return 0;
                    }
                }
                pause_ms(2000);
            }
        }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
        // SAFETY: ESP-IDF abort terminates the task without unwinding across C.
        unsafe { abort() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Fake {
        session: Session,
        responses: VecDeque<Option<u8>>,
        writes: Vec<bool>,
        found: bool,
        connected: bool,
        opens: usize,
        stuck: bool,
        full_once: bool,
        failures: usize,
    }
    impl Lamp for Fake {
        fn report(&self, _: bool) {}
        fn session(&mut self) -> &mut Session {
            &mut self.session
        }
        fn random(&self) -> [u8; 17] {
            [7; 17]
        }
        fn exchange(&mut self, request: Frame, timeout: u32) -> Option<Reply> {
            if request == protocol::power(true) || request == protocol::power(false) {
                self.writes.push(request[2] == 1);
            }
            assert_eq!(
                timeout,
                match request[..2] {
                    [0xe7, 1] => 6000,
                    [0xe7, 2] => 1000,
                    _ => COMMAND_TIMEOUT_MS,
                }
            );
            let value = self.responses.pop_front().unwrap()?;
            let mut reply = protocol::frame(&[request[0], request[1], value]);
            let identity = |_: &protocol::Key, _: bool, _: &mut protocol::Key| Ok::<_, ()>(());
            assert!(self.session.encode(&mut reply, identity).unwrap());
            self.session.receive(&request, &reply, identity).unwrap()
        }
    }
    fn fake(responses: &[Option<u8>]) -> Fake {
        Fake {
            session: Session::new(true),
            responses: responses.iter().copied().collect(),
            writes: vec![],
            found: true,
            connected: false,
            opens: 0,
            stuck: false,
            full_once: false,
            failures: 0,
        }
    }

    #[test]
    fn read_only_never_sets_power_even_without_confirmation() {
        let mut lamp = fake(&[Some(0), None, Some(1)]);
        assert_eq!(probe(&mut lamp, false), Some(()));
        assert!(lamp.writes.is_empty());
    }
    #[test]
    fn invalid_power_or_missing_session_stops_before_any_write() {
        for mut lamp in [fake(&[None]), fake(&[Some(0), Some(0), Some(2)])] {
            assert!(probe(&mut lamp, true).is_none());
            assert!(lamp.writes.is_empty());
        }
    }
    #[test]
    fn command_repeats_only_the_observed_state() {
        for state in [0, 1] {
            let mut lamp = fake(&[Some(0), Some(0), Some(state), Some(0), Some(state)]);
            assert!(probe(&mut lamp, true).is_some());
            assert_eq!(lamp.writes, [state == 1]);
        }
    }
    #[test]
    fn command_requires_ack_and_matching_readback() {
        for mut lamp in [
            fake(&[Some(0), Some(0), Some(1), None]),
            fake(&[Some(0), Some(0), Some(1), Some(0), Some(0)]),
        ] {
            assert!(probe(&mut lamp, true).is_none());
            assert_eq!(lamp.writes, [true]);
        }
    }

    impl Link for Fake {
        fn connected(&self) -> bool {
            self.connected
        }
        fn found(&self) -> bool {
            self.found
        }
        fn open(&mut self) -> Open {
            self.session = Session::new(true);
            self.opens += 1;
            if std::mem::take(&mut self.full_once) {
                return Open::Full;
            }
            if self.failures > 0 {
                self.failures -= 1;
                return Open::Failed;
            }
            if !self.found {
                return Open::Failed;
            }
            self.connected = true;
            Open::Ready
        }
        fn close(&mut self) -> bool {
            self.connected = self.stuck;
            !self.stuck
        }
    }

    #[test]
    fn four_sessions_keep_their_own_state_and_only_reopen_the_dropped_link() {
        let mut lamps: [Fake; 4] =
            std::array::from_fn(|_| fake(&[Some(1), None, Some(1), Some(0)]));
        assert_eq!(Pool::default().poll(&mut lamps, false), Some(4));
        lamps[1].connected = false;
        lamps[1].responses.extend([None, Some(0)]);
        assert_eq!(Pool::default().poll(&mut lamps, false), Some(4));
        assert!(
            lamps
                .iter()
                .all(|l| l.writes.is_empty() && l.responses.is_empty())
        );
        assert_eq!(lamps.map(|l| l.opens), [1, 2, 1, 1]);
    }

    #[test]
    fn missing_lamp_and_bad_reply_do_not_block_a_healthy_lamp() {
        let mut lamps = [
            fake(&[]),
            fake(&[None]),
            fake(&[Some(1), None, Some(1), Some(0)]),
        ];
        lamps[0].found = false;
        assert_eq!(Pool::default().poll(&mut lamps, false), Some(1));
        assert_eq!(lamps[0].opens, 0);
        lamps[1].responses.extend([Some(1), None, Some(0)]);
        assert_eq!(Pool::default().poll(&mut lamps, false), Some(2));
        assert_eq!(lamps[2].opens, 1);
    }

    #[test]
    fn unresolved_disconnect_stops_before_reusing_the_context() {
        let mut lamps = [fake(&[None])];
        lamps[0].connected = true;
        lamps[0].stuck = true;
        assert_eq!(Pool::default().poll(&mut lamps, false), None);
    }

    #[test]
    fn controller_limit_rotates_only_after_a_read_and_never_starves_lamp_four() {
        let mut lamps: [Fake; 4] = std::array::from_fn(|_| fake(&[Some(1); 12]));
        lamps[3].full_once = true;
        let mut pool = Pool::default();
        for victim in 0..4 {
            assert_eq!(pool.poll(&mut lamps, false), Some(4));
            assert_eq!(active(&lamps), 3);
            assert!(!lamps[victim].connected);
            assert_eq!(pool.limit, Some(3));
        }
        assert!(lamps.iter().all(|l| l.writes.is_empty()));
    }

    #[test]
    fn retries_setup_once_without_replaying_commands() {
        let mut lamps = [fake(&[Some(1), None, Some(0), Some(1), Some(0)]), fake(&[])];
        lamps[0].failures = 1;
        lamps[1].failures = 5;
        assert_eq!(Pool::default().poll(&mut lamps, true), Some(1));
        assert_eq!(lamps[0].writes, [false]);
        assert_eq!(lamps.map(|l| l.opens), [2, 2]);
    }
}
