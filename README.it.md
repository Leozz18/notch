<h1 align="center">Notch</h1>

<p align="center">
  <b>Un notch dinamico per Windows 11.</b><br>
  Musica, volume delle app, file, appunti, timer, cuffie e scambio con Android, in cima allo schermo.
</p>

<p align="center">
  <img src="assets/demo.gif" width="748" alt="Notch si apre con un clic: musica, volume delle app, cuffie, timer, file e calendario">
</p>

<p align="center">
  <a href="https://github.com/Leozz18/notch/releases/latest"><img src="https://img.shields.io/github/v/release/Leozz18/notch?style=flat-square&label=release&color=d71921" alt="Ultima release"></a>
  <a href="https://github.com/Leozz18/notch/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/Leozz18/notch/build.yml?branch=main&style=flat-square&label=build" alt="Stato della build"></a>
  <img src="https://img.shields.io/badge/Windows-11-111?style=flat-square" alt="Windows 11">
  <img src="https://img.shields.io/badge/Rust-2024-111?style=flat-square" alt="Rust 2024">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licenza-MIT-111?style=flat-square" alt="Licenza MIT"></a>
</p>

<p align="center">
  <b><a href="https://github.com/Leozz18/notch/releases/latest/download/Notch.exe">Scarica Notch.exe</a></b>
  &nbsp;·&nbsp; <a href="#funzioni">Funzioni</a>
  &nbsp;·&nbsp; <a href="#scambio-con-android">Android</a>
  &nbsp;·&nbsp; <a href="README.md">English</a>
</p>

Notch è una piccola barra in cima allo schermo. Mostra il brano in riproduzione, si apre con un clic e si fa da parte quando una finestra è a schermo intero. È un solo file, scritto in Rust e disegnato direttamente dalla scheda grafica.

https://github.com/user-attachments/assets/4d03fd4d-9108-4452-af7c-f784dc00e710




## Funzioni

<table>
  <tr>
    <td width="50%"><img src="assets/musica.png" alt="Scheda Musica"><br><b>Musica</b><br>Brano, copertina, avanzamento e volume di qualsiasi programma che Windows riconosce, come Spotify o il browser.</td>
    <td width="50%"><img src="assets/file.png" alt="Scheda File"><br><b>File</b><br>Trascina i file sul notch per tenerli a portata di mano, poi trascinali dove servono.</td>
  </tr>
  <tr>
    <td><img src="assets/telefono.png" alt="Richiesta dal telefono e invio al telefono"><br><b>Android</b><br>Manda e ricevi file con Quick Share, senza installare niente sul telefono.</td>
    <td><img src="assets/appunti.png" alt="Scheda Appunti"><br><b>Appunti</b><br>Le ultime 30 cose copiate, con la possibilità di fissarle. Ciò che i gestori di password segnano come riservato non viene conservato.</td>
  </tr>
  <tr>
    <td><img src="assets/timer.png" alt="Scheda Timer"><br><b>Timer</b><br>Fino a cinque insieme, ognuno con il suo colore e, se vuoi, un nome. Da 5 secondi a 3 ore, alla fine suona.</td>
    <td><img src="assets/cuffie.png" alt="Scheda Cuffie"><br><b>Cuffie</b><br>Batteria, riduzione del rumore e trasparenza, senza aprire il telefono. Nothing e CMF; Sony e Galaxy Buds in una <a href="https://github.com/Leozz18/notch/releases/tag/v1.4.0-cuffie">versione di prova</a>.</td>
  </tr>
</table>

<p align="center"><img src="assets/calendario.png" width="480" alt="Calendario"></p>

**Calendario.** Tocca l'ora in alto a destra. Sfogli i mesi con la rotella e di ogni giorno vedi settimana, distanza da oggi e feste italiane.

<p align="center"><img src="assets/volumi.png" width="480" alt="Volumi delle app"></p>

**Volumi.** Tocca l'altoparlante in alto per regolare o silenziare ogni app che usa l'audio. I punti più chiari si muovono con il suono: vedi subito chi sta suonando.

**Cuffie.** La scheda mostra solo ciò che le tue cuffie sanno fare. Nothing e CMF sono provate con le CMF Buds. **Sony e Galaxy Buds sono in prova**, in una [versione a parte](https://github.com/Leozz18/notch/releases/tag/v1.4.0-cuffie): il collegamento segue protocolli già ricostruiti da altri, ma non è ancora stato verificato su cuffie vere. Se le hai, [racconta come va](https://github.com/Leozz18/notch/issues) indicando il modello.

**Video.** Trascina sul notch un link di YouTube: si apre un player sempre in primo piano, da spostare e ridimensionare dove vuoi.

**Aspetto.** Quattro temi, cinque colori, tre dimensioni e tre posizioni. Le funzioni che non usi si possono spegnere.

**Lingua.** Italiano o inglese: la scegli al primo avvio e puoi cambiarla quando vuoi nelle impostazioni.

<p align="center"><img src="assets/lingua.png" width="480" alt="Scelta della lingua al primo avvio"></p>

<p align="center"><img src="assets/impostazioni.png" width="620" alt="Finestra delle impostazioni"></p>

## Installazione

1. Scarica [`Notch.exe`](https://github.com/Leozz18/notch/releases/latest/download/Notch.exe) e mettilo in una cartella a tua scelta.
2. Aprilo. Se Windows mostra un avviso, scegli **Ulteriori informazioni → Esegui comunque**: compare perché il programma non ha una firma digitale a pagamento.
3. Scegli la lingua.
4. Se Windows chiede il permesso di usare la rete, consentilo: serve solo a ricevere file dal telefono.

Quando Notch è aperto trovi la sua icona vicino all'orologio. Clic con il tasto destro sull'icona o sul notch per aprire le impostazioni o chiuderlo. Per rimuoverlo, disattiva l'avvio automatico se l'avevi acceso, chiudilo, poi elimina il file e la cartella `%LOCALAPPDATA%\Notch`.

**Requisiti:** Windows 11 a 64 bit. Il player usa WebView2, già presente nel sistema.

## Scambio con Android

Telefono e PC devono essere collegati allo stesso router, con il Bluetooth acceso.

| Dal telefono al PC | Dal PC al telefono |
|:--|:--|
| Tocca **Condividi → Quick Share** | Trascina un file sul notch e lascialo su **Invia al telefono** |
| Scegli il nome del PC | Scegli il telefono, oppure inquadra il codice QR |
| Controlla il codice e premi **Accetta** sul notch | Conferma sul telefono |

I file ricevuti finiscono in Download. Il trasferimento è cifrato e resta nella rete di casa. Da **Impostazioni → Telefono** scegli chi può trovare il PC. Le cartelle non si possono inviare.

## Leggerezza

Quando non succede niente il programma dorme: non ci sono controlli periodici in sottofondo e le funzioni spente non occupano risorse. Misurato su un PC con schermo a 144 Hz:

| | |
|:--|:--|
| CPU a riposo | meno dell'1% di un core |
| Memoria | da 40 a 75 MB circa |
| Animazioni | un fotogramma ogni 6,9 ms, cioè 144 al secondo |

Mentre guardi un video consuma di più, perché si accende il motore del browser. Si spegne del tutto quando chiudi il player.

## Privacy

Notch non raccoglie dati e non richiede un account. Usa la rete solo per i video di YouTube che apri tu e per lo scambio con il telefono. Impostazioni, elenco dei file e appunti fissati restano sul PC, in `%LOCALAPPDATA%\Notch`; gli appunti non fissati spariscono alla chiusura.

## Compilare dal codice

Servono [Rust](https://rustup.rs) e gli strumenti C++ di Visual Studio con il Windows SDK.

```powershell
git clone https://github.com/Leozz18/notch
cd notch
cargo build --release
```

Il programma è in `target\release\notch.exe`. `cargo test` esegue i test, e `notch.exe --demo --pin` apre una prova con dati finti.

<details>
<summary>Com'è organizzato il codice</summary>

| File | Compito |
|:--|:--|
| `main.rs`, `app.rs` | finestra, stato e disegno del notch |
| `gfx.rs`, `dots.rs`, `anim.rs` | Direct2D, caratteri a punti, molle |
| `media.rs`, `audio.rs` | musica, volume |
| `buds.rs`, `sony.rs`, `samsung.rs` | collegamento con le cuffie, lingua di ogni marca |
| `files.rs`, `clip.rs`, `link.rs` | trascinamento, appunti, riconoscimento dei link |
| `video.rs`, `video.html` | player di YouTube |
| `quick.rs`, `radar.rs`, `share.rs` | protocollo Quick Share, ricerca dei telefoni, scambi |
| `crypto.rs`, `proto.rs` | cifratura con le funzioni di Windows, messaggi |
| `timer.rs`, `chime.rs` | conto alla rovescia, suono |
| `mixer.rs`, `sessions.rs` | volumi delle app, sessioni audio di Windows |
| `calendar.rs` | calendario e feste |
| `tray.rs` | icona vicino all'orologio |
| `panel.rs`, `settings.rs`, `lang.rs` | impostazioni, lingue |

</details>

## Ringraziamenti

- [V-Notch](https://github.com/w0otdev/V-Notch), da cui è nata l'idea.
- [NearDrop](https://github.com/grishka/NearDrop), per la descrizione pubblica del protocollo Quick Share.
- Le librerie elencate in [THIRD-PARTY.md](THIRD-PARTY.md).

Progetto indipendente, non collegato a Nothing, CMF, Sony, Samsung, Google o Microsoft. I marchi appartengono ai rispettivi proprietari.

Distribuito con [licenza MIT](LICENSE).
