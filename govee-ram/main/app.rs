//! The board application. ESP-IDF owns startup, the scheduler and the BLE stack.
#![cfg_attr(not(test), no_std)]

#[derive(Clone, Copy)]
enum Request {
    First,
    Confirm,
    Read,
    Set(bool),
}

trait Lamp {
    fn exchange(&mut self, request: Request) -> Option<u8>;
    fn report(&self, on: bool);
}

fn power(lamp: &mut impl Lamp) -> Option<bool> {
    match lamp.exchange(Request::Read)? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn probe(lamp: &mut impl Lamp, check_command: bool) -> Option<()> {
    lamp.exchange(Request::First)?;
    // Some lamps accept the session without sending the second acknowledgement.
    let _ = lamp.exchange(Request::Confirm);
    let original = power(lamp)?;
    lamp.report(original);
    if check_command {
        lamp.exchange(Request::Set(original))?;
        if power(lamp)? != original {
            return None;
        }
    }
    Some(())
}

#[cfg(not(test))]
mod board {
    use super::*;

    type Key = [u8; 16];
    type Frame = [u8; 20];

    unsafe extern "C" {
        fn ble_start_scan() -> bool;
        fn ble_found(index: u32) -> bool;
        fn ble_open(index: u32) -> bool;
        fn ble_can_retry() -> bool;
        fn ble_subscribe() -> bool;
        fn ble_close() -> bool;
        fn ble_send(frame: *const Frame) -> bool;
        fn ble_recv(frame: *mut Frame, timeout_ms: u32) -> bool;
        fn probe_time_ms() -> u32;
        fn report_power(index: u32, on: bool);
        fn report_result(index: u32, success: bool);
        fn abort() -> !;

        static lamp_initial_key: Key;
        fn lamp_handshake(step: u8, frame: *mut Frame) -> bool;
        fn lamp_query(key: *const Key, frame: *mut Frame) -> bool;
        fn lamp_power(key: *const Key, on: bool, frame: *mut Frame) -> bool;
        fn lamp_decode(key: *const Key, frame: *const Frame, plain: *mut Frame) -> bool;
    }

    struct Session {
        index: u32,
        key: Key,
    }

    impl Lamp for Session {
        fn report(&self, on: bool) {
            // SAFETY: The adapter receives only values, with the zero-based index from app_main.
            unsafe { report_power(self.index, on) }
        }

        fn exchange(&mut self, request: Request) -> Option<u8> {
            let mut wire = [0; 20];
            // SAFETY: The C codec and queue functions synchronously consume fixed-size
            // buffers. Neither adapter retains the pointers after returning.
            unsafe {
                let (op, sub, timeout, encoded) = match request {
                    Request::First => (0xe7, 1, 6000, lamp_handshake(1, &mut wire)),
                    Request::Confirm => (0xe7, 2, 1000, lamp_handshake(2, &mut wire)),
                    Request::Read => (0xaa, 1, 2200, lamp_query(&self.key, &mut wire)),
                    Request::Set(on) => (0x33, 1, 2200, lamp_power(&self.key, on, &mut wire)),
                };
                if !encoded || !ble_send(&wire) {
                    return None;
                }
                let key = if op == 0xe7 {
                    &lamp_initial_key
                } else {
                    &self.key
                };
                let started = probe_time_ms();
                let mut reply = [0; 20];
                loop {
                    let elapsed = probe_time_ms().wrapping_sub(started);
                    if elapsed >= timeout || !ble_recv(&mut wire, timeout - elapsed) {
                        return None;
                    }
                    if !lamp_decode(key, &wire, &mut reply) || reply[..2] != [op, sub] {
                        continue;
                    }
                    if matches!(request, Request::First) {
                        self.key.copy_from_slice(&reply[2..18]);
                    }
                    return Some(reply[2]);
                }
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn run_lamps(count: u32, check_command: bool) -> u32 {
        let mut passed = 0;
        // SAFETY: Called once by app_main with the target array length. Only this task
        // initiates connections. Finish each disconnect before opening the next lamp.
        unsafe {
            if !ble_start_scan() {
                return 0;
            }
            for index in 0..count {
                if !ble_found(index) {
                    continue;
                }
                if !ble_open(index) {
                    if !ble_can_retry() {
                        break;
                    }
                    if !ble_open(index) {
                        continue;
                    }
                }
                let mut lamp = Session {
                    index,
                    key: [0; 16],
                };
                let ok = ble_subscribe() && probe(&mut lamp, check_command).is_some();
                report_result(index, ok);
                if !ble_close() {
                    break;
                }
                passed += u32::from(ok);
            }
        }
        passed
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
        responses: VecDeque<Option<u8>>,
        writes: Vec<bool>,
    }
    impl Lamp for Fake {
        fn report(&self, _: bool) {}
        fn exchange(&mut self, request: Request) -> Option<u8> {
            if let Request::Set(on) = request {
                self.writes.push(on);
            }
            self.responses.pop_front().unwrap()
        }
    }
    fn fake(responses: &[Option<u8>]) -> Fake {
        Fake {
            responses: responses.iter().copied().collect(),
            writes: vec![],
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
}
