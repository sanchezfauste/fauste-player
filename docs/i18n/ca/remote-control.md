# Control remot

Fauste Player es pot llegir i manejar per la xarxa a través d'una API HTTP,
amb actualitzacions en directe, i a través d'OSC. Una pàgina web, una
aplicació de mòbil, l'automatització d'una emissora o una superfície de
control les poden usar. Està **desactivat** fins que l'actives, i al principi
només respon en aquest ordinador.

## Activar-lo {#turning-it-on}

![Configuració, Remot: l'API HTTP activada i escoltant en aquest ordinador, i l'OSC desactivat](../../images/guide/settings-remote.png)

Obre **Configuració → Remot** i marca **Permetre el control remot per HTTP**
(o **Permetre el control per OSC**). La línia sota cada interruptor diu si el
servidor està escoltant, i on, o per què no s'ha iniciat. Els canvis
s'apliquen a l'instant; no cal reiniciar. Un camp de text (una adreça, el
testimoni, una llista) s'aplica quan el deixes, obres una altra secció o
tanques Configuració; un valor que encara no és vàlid conserva el que s'està
usant, i Esc cancel·la el que has escrit.

També pots editar `config.json` mentre Fauste Player és tancat (vegeu
[Dades i còpies de seguretat](data-and-backups.md) per saber on és). Dins de
l'objecte `"config"`, posa `remote.http.enabled` a `true`:

    {
      "schema_version": 1,
      "config": {
        …
        "remote": {
          "http": { "enabled": true }
        }
      }
    }

Escolta a `http://127.0.0.1:7380`. Iniciar-lo mai no reprodueix res; només
actuen les peticions.

## Escoltar a la xarxa de l'estudi {#listening-on-the-studio-network}

Per accedir-hi des d'altres ordinadors, posa `bind` a `0.0.0.0` (o a una de
les adreces d'aquest ordinador) i defineix un **testimoni** d'almenys 16
caràcters. A Configuració → Remot, **Generar** crea un testimoni aleatori
llarg. Està amagat fins que prems **Mostrar**, i **Copiar** el posa al
porta-retalls per al client. Sense testimoni el servidor es nega a iniciar-se,
i el registre en diu el motiu.

    "remote": {
      "http": {
        "enabled": true,
        "bind": "0.0.0.0",
        "port": 7380,
        "token": "a-long-random-secret-of-your-own"
      }
    }

Els clients envien el testimoni com a `Authorization: Bearer <token>`. L'API
no està xifrada. Mantén-la en una xarxa d'estudi de confiança, o posa-la
darrere d'un servidor intermediari invers amb HTTPS.

## Pàgines web {#web-pages}

Una pàgina web servida des d'una altra adreça només pot usar l'API si el seu
origen (per exemple `https://studio.example`) és llistat a `cors_origins`.
Les peticions d'altres pàgines es refusen, fins i tot en aquest ordinador,
de manera que una pàgina que tinguis oberta per casualitat no pot manejar el
reproductor. `"*"` (qualsevol origen) només s'accepta juntament amb un
testimoni.

## Què pot fer un client {#what-a-client-can-do}

Un client pot:

- llegir els reproductors, les llistes, les pistes (amb caràtula i forma
  d'ona) i la cartutxera;
- reproduir, posar en pausa, aturar, fer fos, reiniciar i tornar enrere;
- triar l'entrada següent (també l'entrada en antena: es reprodueix una
  vegada més), preescoltar (una preescolta que se sentiria a l'antena mentre
  hi sona alguna cosa es refusa tret que la petició digui `"force": true`; vegeu
  la referència de l'API) i cercar (en un reproductor aturat, una cerca tria
  on Play inicia l'entrada següent, i una cerca abans del seu cue-in comença
  al cue-in);
- definir volums, modes, stop al final de l'actual, i les marques de
  repetició i de stop al final d'una entrada;
- disparar, aturar i preescoltar cartutxos, i canviar la pàgina de cartutxos
  mostrada;
- editar: crear, canviar el nom i eliminar llistes; afegir una pista que ja és
  carregada, i treure, moure o duplicar entrades; crear, canviar el nom,
  canviar la mida i eliminar pàgines de cartutxos, i configurar un cartutx
  (nom, tipus, color, bucle, exclusiu) amb una pista carregada; definir o
  restablir marcadors; excloure una pista de la [normalització de la
  sonoritat](loudness.md) o ajustar-la.

- executar l'[automatització](automation.md): les columnes **Graella** i
  **Musicalitzador** són reproductors com els altres (`role` `log` i
  `music_fill`, sense número). Reproduir a la Graella posa en marxa
  l'automatització; Pausa, Stop, Stop amb fos o Stop al final a la Graella
  l'aturen, com a la pantalla. `GET /api/v1/automation` diu si està en
  marxa, què ve a continuació i quan comença el bloc següent;
  `GET /api/v1/automation/log` llista les files de la Graella amb les seves
  hores i estats; `PUT /api/v1/automation/next` tria el següent element de
  la Graella i `DELETE` el torna al rellotge;
  `PUT /api/v1/automation/rotation` canvia la rotació que reprodueix el
  musicalitzador; i `GET /api/v1/automation/as-run` dona el que ha sortit en
  antena i el que s'ha perdut avui i ahir;
- editar la Graella d'avui o d'una data posterior, com a la pantalla:
  afegir pistes, categories o un musicalitzador, treure o moure elements,
  marcar una hora fixa, moure, afegir, treure o restaurar un bloc
  (`POST /api/v1/automation/log/<date>/edits`). Com a la pantalla, la fila
  en antena i les anteriors no poden canviar.

Treure el que és en antena es refusa, com a la pantalla. Els fitxers que
encara no estan carregats no es poden afegir de manera remota: són en aquest
ordinador, de manera que afegeix-los primer aquí.

Un botó atenuat a la pantalla també es refusa de manera remota.

Un reproductor la sortida Main del qual és [bit perfect](bit-perfect.md#what-it-costs)
continua funcionant de manera remota, amb els mateixos límits que a la
pantalla: `play` i `previous` canvien a l'instant, sense fos encadenat, i el
seu volum es manté al 100 %. Un volum per sota del 100 % es refusa (`409`, amb
el motiu), i exactament el 100 % s'accepta. Cada reproductor diu si el seu
volum és retingut (`fader_locked`).

Un volum enviat com a posició de fader (el `fader` de l'API, l'OSC `/volume`)
és una posició a l'escala pròpia del fader de la pantalla, de 0 (silenci) a 1
(0 dB): 0,9 és uns −2,5 dB, 0,8 uns −5,3 dB i 0,5 uns −16 dB. Les versions
anteriors feien servir una altra escala (0,8 era −12 dB, 0,5 era −30 dB), de
manera que un script escrit per a elles ara estableix nivells més alts:
comprova'n els valors.

Cada pista porta la seva mesura de sonoritat (`loudness`, `null` fins que es
mesura) i el seu ajust (`loudness_edit`: `excluded` i `trim_db`). Un reproductor
que sona o és en pausa, i cada cartutx que sona, diu amb quin guany de
[normalització](loudness.md) ha començat la seva pista i per què
(`normalization`: `gain_db` i un `status` com `applied`, `not_measured` o
`bit_perfect`). `PUT /api/v1/tracks/<id>/loudness` amb
`{"excluded": false, "trim_db": -1.5}` canvia l'ajust, com fa la finestra
**Sonoritat…**; un ajust més enllà de l'ajust màxim es refusa (`409`, amb el
motiu). Els ajustos de normalització en si (activada o desactivada, l'objectiu,
els límits) només es canvien en aquest ordinador. L'OSC i el MIDI no tenen
controls de sonoritat.

La referència completa és a [la documentació tècnica](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md).

Prova-ho des d'un terminal:

    curl -s http://127.0.0.1:7380/api/v1/players
    curl -s -X POST http://127.0.0.1:7380/api/v1/players/<id>/play
    curl -s http://127.0.0.1:7380/api/v1/automation

Res remot no pot posar res en antena per si sol després d'una arrencada:
l'automatització espera que algú premi Reproduir, a la pantalla o a través de
l'API.

## Actualitzacions en directe {#live-updates}

Un client pot seguir els canvis a mesura que passen en lloc de preguntar una
vegada i una altra. `GET /api/v1/events` és un flux d'esdeveniments: primer
tot l'estat, després cada canvi de reproductor, llista, pista o cartutxera, i
els temps del que sona diverses vegades per segon. L'automatització n'afegeix
tres: `automation` (el seu estat ha canviat), `log` (les files de la Graella
han canviat, també només pel rellotge: torna a llegir la Graella) i `as_run`
(un element més ha sortit en antena o s'ha perdut).

    curl -sN http://127.0.0.1:7380/api/v1/events

Una pàgina web usa `EventSource`. Els navegadors no hi poden enviar el
testimoni com a capçalera, de manera que va a l'adreça:
`/api/v1/events?token=<token>`.

## OSC {#osc}

OSC és el protocol habitual de les superfícies de control, les taules
d'il·luminació i el programari de control d'espectacles. Activa'l amb
`remote.osc.enabled`. Escolta al port UDP 7381 d'aquest ordinador. Per
acceptar paquets d'altres ordinadors, posa `remote.osc.bind` a `0.0.0.0` i
llista-ne les adreces o subxarxes a `remote.osc.allowed_sources` (per exemple
`"192.168.1.0/24"`). OSC no té contrasenya, de manera que mantén-lo en una
xarxa d'estudi de confiança.

Els reproductors es numeren 1, 2, 3… tal com apareixen a la pantalla. Les
columnes **Graella** i **Musicalitzador** (vegeu [Automatització](automation.md))
no tenen número: són `/fauste/log/…` i `/fauste/music/…`, amb les mateixes
accions (`/fauste/log/play` posa en marxa l'automatització) i
`stop-after-current` (1 activat, 0 desactivat). Els subscriptors també reben
`/fauste/log/running` i les hores d'inici del següent element i del següent
bloc. Els cartutxos es numeren a la pàgina mostrada.

    oscsend localhost 7381 /fauste/player/1/play
    oscsend localhost 7381 /fauste/player/2/volume f 0.8
    oscsend localhost 7381 /fauste/cart/3/fire

Una superfície que vol mostrar l'estat (llums, noms, comptes enrere) se
subscriu, i aleshores rep cada valor una vegada i després només el que
canvia. Quan un reproductor o un botó de cartutx desapareix (menys
reproductors, una pàgina més petita), les seves adreces reben un valor buit
una vegada, de manera que la superfície les esborra. S'ha de tornar a
subscriure en un minut (`subscription_ttl_secs`) per continuar rebent:

    oscdump 9000 &
    oscsend localhost 7381 /fauste/subscribe i 9000

En un reproductor la sortida Main del qual és bit perfect, els missatges
`/volume` es refusen (el registre ho anota) i el reproductor envia
`/volume-locked` 1 als subscriptors (0 altrament).

Un subscriptor pot indicar qualsevol port de la seva pròpia adreça, i se'n
conserven fins a `max_subscribers`. Per tant, qualsevol que pugui enviar
també es pot subscriure. És un motiu més per mantenir OSC en una xarxa de
confiança.

`oscsend` i `oscdump` vénen amb liblo (`liblo-tools` a Debian i Ubuntu). La
llista completa d'adreces és a
[la documentació tècnica](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md#osc).

## Tots els ajustos {#all-settings}

| Ajust | Per defecte | Significat |
|---|---|---|
| `remote.http.enabled` | `false` | Activa l'API |
| `remote.http.bind` | `127.0.0.1` | Adreça on escoltar (una adreça IP) |
| `remote.http.port` | `7380` | Port (1024–65535) |
| `remote.http.token` | buit | Necessari fora d'aquest ordinador; almenys 16 caràcters |
| `remote.http.cors_origins` | cap | Orígens web que poden cridar l'API |
| `remote.http.request_timeout_ms` | `10000` | El màxim que pot trigar una petició |
| `remote.http.max_body_bytes` | `65536` | El cos de petició més gran |
| `remote.http.max_event_clients` | `16` | Fluxos d'esdeveniments en directe alhora |
| `remote.osc.enabled` | `false` | Activa l'OSC |
| `remote.osc.bind` | `127.0.0.1` | Adreça on escoltar |
| `remote.osc.port` | `7381` | Port UDP (1024–65535) |
| `remote.osc.allowed_sources` | aquest ordinador | Adreces o subxarxes els paquets de les quals s'accepten |
| `remote.osc.max_subscribers` | `16` | Subscriptors alhora |
| `remote.osc.subscription_ttl_secs` | `60` | Una subscripció no renovada en aquest temps s'acaba |
| `remote.events.position_interval_ms` | `250` | Amb quina freqüència es publiquen els temps mentre sona |

Els valors fora d'interval es corregeixen quan es carrega el fitxer, i la
correcció es registra.
