---
status: accepted (2027-01-01)
---

# A person can speak into the message field, and this computer writes it down

The core has had all of it but the microphone: it fetches whisper.cpp and a model, writes down a recording, and hints at the words of the project and the conversation. Bots use it for voice messages. Coy's desktop has no browser inside that could record, which is how Mixdog's does it, so no screen offered it.

## Decisions

1. **The desktop records by the system's own interface.** On Windows that is WASAPI, by the `windows` crate that the desktop has anyway. On Linux it is PulseAudio's simple interface, which PipeWire answers to as well, loaded when somebody first speaks (`libpulse-simple.so.0`). No library for sound is linked, so Coy starts on a computer that has none, and says there that it cannot record.
2. **What is recorded is what whisper wants:** one channel, 16,000 samples a second, 16 bits, as a WAV file in memory. The system converts. It goes to the core by `voice/transcribeAudio` and nowhere else, is never written to a disk by the desktop, and is gone when it was written down or thrown away.
3. **The system's default microphone is used.** Which one that is, and whether programs may use it, is the system's setting. Coy has no list of its own, and says where the system's is when it is refused.
4. **A press begins and a press ends it.** The level shows that something is heard. Escape throws the take away. It ends by itself after two minutes, which is what the core takes at once. The words land at the cursor of the conversation in which the person began to speak, also when they have gone to another one meanwhile, and they are never sent by themselves.
5. **Nothing is fetched before somebody asks for it.** The first press offers the download with its size. There are two models: the one that the core has had (`large-v3-turbo`, 874 MB), and a small one (`small`, 190 MB) for computers without a graphics card. Coy marks one of them, from what the computer has, as with the local models (ADR 0062).
6. **It is switched on and off in Settings,** with the model and a list of words that are often misheard. Removing it frees the disk.
7. **The phone is left alone.** Every keyboard of Android can write down speech.

## Considered

- **`cpal`.** It is the usual crate for this. On Linux it links ALSA, and a program that links a missing library does not start at all.
- **Having the core record.** It runs without a person's session in some installations, and the phone's core is another computer's. The microphone belongs to the program that is before the person.
- **ffmpeg, which the core fetches anyway, as the recorder.** It needs the name of a device, and is there only after the download.
- **A cloud service.** ADR 0003.
- **A model between the two.** Eight Korean sentences of 14 seconds on average (FLEURS), on four cores and no graphics card, with the arguments that the core uses: `small` gets 5.6 % of the letters wrong in 9.8 s a sentence, `medium` 4.0 % in 27.9 s, `large-v3-turbo` 3.8 % in 28.4 s as `q8_0` and 3.4 % in 35.6 s as `q5_0`. What is between is as slow as the large one.
