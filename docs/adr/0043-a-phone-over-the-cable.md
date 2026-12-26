---
status: accepted (2026-12-26). The owner asked for a USB way beside the network; how it is done is mine. It has yet to be tried with a real phone and a real Windows
---

# A phone over the cable, on the network that the phone itself makes

A phone reaches the computer in the same network (ADR 0023) or through a way that the person has opened (ADR 0041). Some have neither: a computer in a company's or a school's network that keeps its devices apart, a phone on mobile data alone, no Wi-Fi at all. The owner asked on 2026-12-26 for USB, for the people who do not share a network.

## Decisions

1. **The cable carries the whole connection**, the pairing and everything after it. The UAC Remote Controller hands the phone only its invitation over USB and goes on over the network, which does not help where there is none in common.
2. **The network is the phone's USB tethering.** The phone makes a network of two over the cable. Windows has the driver, no app needs a right for it, and neither USB debugging nor a driver of ours is needed. To Coy it is one more network interface: the same port, the same pinned keys. Only the digits are left out where the computer is sure that the phone at the cable is the one that answers ([ADR 0044](0044-the-computer-checks-the-digits-of-the-phone.md)).
3. **The phone looks for the computer in the networks that it makes itself.** The computer gets another address there each time, so a stored one is worth little. For every interface that belongs to none of Android's networks (USB tethering, and a hotspot just the same) the app asks the 254 addresses of its own /24 for the port that it knows. The key decides who is right, as everywhere. It asks no other network in this way.
4. **The pairing screen waits for the cable.** A pairing used to be refused where the computer has no address. Now the screen says how to connect the phone by cable and goes on to the code by itself once there is an address. Beside a code it offers the same page. A code that is shown is made anew when an address comes along, as before.
5. **The person is told what it costs.** While tethering is on, Windows may send the computer's own traffic over the phone, and so over its mobile data. The app and the screen say so where they ask for it.
6. **A connection over the cable is not mobile data**, also when the phone's default network is. Files go without a question.

## Considered

- **Accessory mode (AOA), as in UAC.** On Windows a program reaches the phone only through an interface that has WinUSB, and since Android 10 that is the one for debugging. UAC's own notes record no run with a real phone.
- **The port forwarding of `adb`.** It works well and is what developers know, but it needs the developer options and a key accepted for debugging, which gives far more than this connection does. It can come as a second way for those who have it on already.
- **The computer calls the phone.** That would go round a firewall that lets nothing in on a network that Windows takes for a public one. The app would have to listen, and the roles in the protocol would turn. If the firewall proves to be in the way, this is where to go on.
