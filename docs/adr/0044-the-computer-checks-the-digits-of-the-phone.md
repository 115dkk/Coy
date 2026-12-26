---
status: accepted (2026-12-26); amends decision 4 of ADR 0023. The owner asked for digits that are typed and for the reasons of who shows and who checks
---

# The phone shows six digits, and the computer takes them in and checks them

Until now both screens showed the six digits, and the person pressed "They match" on the computer. That is the weakest link of the pairing: whoever is in a hurry presses it without looking. The owner proposed on 2026-12-26 that one side shows them and the other has them typed in.

## Decisions

1. **The phone shows, the computer checks.** The two sides do not need the same thing. The phone has scanned the QR code, and with it the digest of the computer's key: a computer that cannot prove that key is turned away before anything is said, whoever stands in between. The computer has nothing of the kind about the phone. It knows that somebody has the code, and the code can be photographed over a shoulder. So the computer has to be the one that is convinced. Were it the other way round, a stranger's phone would simply claim that the right digits had been typed into it.
2. **The computer does not show the digits, and says so to nobody.** The core keeps them, the pairing screen is not told them either. A person who could read them there would copy them from there and never look at the phone.
3. **How the digits are made does not change**: both keys, the secret of the code and a random value from each side, the phone bound to its own before it sees the computer's. They are no secret. What matters is that nobody can choose keys or values so that two different pairs show the same ones: one try, one in a million. That a phone shows them which was in no pairing with this computer is therefore as good as impossible, and typing them proves that the person has the phone that answered in front of them.
4. **Three tries.** A slip of the fingers is no attack. After the third the pairing is over, and nothing is offered but to leave.
5. **By keyboard or on the screen.** The digits are taken from the keyboard as keys, so no input method gets between. A keypad stands on the screen for the mouse and for a finger, since the private desktop has no on-screen keyboard.
6. **At the cable they are left out** (ADR 0043). They keep out whoever has photographed the code. Nobody else can come in over a cable, so scanning the code is enough. The core asks the system for three things, and in doubt it asks for the digits: the connection came in on an interface whose driver is Windows' or Linux's own for a network over USB; the address at the other end is the router of that network, which with USB tethering is the phone itself; there is one such network only. The code stays: it is what gives the phone the computer's key, also against a VPN on the phone that would like to be the computer.
7. **The messages between the two stay as they were.** An app from before shows its digits with other words and is let in the same way.

## For the proof

A proof in Tamarin is planned once this stands still. It can take the check of the digits as a comparison that a machine makes, not one that a person may skip. What it assumes about people is smaller now: that they type what their own phone shows, and that they scan the code of their own computer.

## Considered

- **To show digits on both and have them typed as well.** See 2.
- **A password that both derive a key from (PAKE).** It would make the digits a secret worth guessing at, and needs another handshake beside TLS. With pinned keys and a commitment there is nothing left for it to do.
- **To leave out the QR code at the cable.** The phone would take the first computer that answers in its own network for the right one. A VPN app on the phone could answer first.
