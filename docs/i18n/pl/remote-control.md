# Zdalne sterowanie

Fauste Player można odczytywać i obsługiwać przez sieć za pomocą API HTTP,
z aktualizacjami na żywo, oraz przez OSC. Mogą z nich korzystać strona WWW,
aplikacja na telefon, automatyka stacji lub powierzchnia sterująca.
Jest **wyłączone**, dopóki go nie włączysz, a na początku odpowiada tylko na
tym komputerze.

## Włączanie {#turning-it-on}

![Ustawienia, Zdalne: API HTTP włączone i nasłuchujące na tym komputerze oraz OSC wyłączone](../../images/guide/settings-remote.png)

Otwórz **Ustawienia → Zdalne** i zaznacz **Zezwalaj na sterowanie zdalne przez
HTTP** (lub **Zezwalaj na sterowanie przez OSC**). Wiersz pod każdym
przełącznikiem mówi, czy serwer nasłuchuje i gdzie, albo dlaczego nie
wystartował. Zmiany działają od razu; restart nie jest potrzebny. Pole
tekstowe (adres, token, lista) jest stosowane, gdy je opuścisz, otworzysz
inną sekcję lub zamkniesz Ustawienia; wartość, która jeszcze nie jest
prawidłowa, zachowuje tę używaną, a Esc anuluje to, co wpisałeś.

Możesz też edytować `config.json`, gdy Fauste Player jest zamknięty (gdzie
jest, zob. [Dane i kopie zapasowe](data-and-backups.md)). W obiekcie
`"config"` ustaw `remote.http.enabled` na `true`:

    {
      "schema_version": 1,
      "config": {
        …
        "remote": {
          "http": { "enabled": true }
        }
      }
    }

Nasłuchuje na `http://127.0.0.1:7380`. Jego uruchomienie nigdy niczego nie
odtwarza; działają tylko żądania.

## Nasłuch w sieci studia {#listening-on-the-studio-network}

Aby dotrzeć do niego z innych komputerów, ustaw `bind` na `0.0.0.0` (albo
jeden z adresów tego komputera) i ustaw **token** o długości co najmniej 16
znaków. W Ustawienia → Zdalne **Generuj** tworzy długi losowy token. Jest
ukryty, dopóki nie naciśniesz **Pokaż**, a **Kopiuj** umieszcza go w
schowku dla klienta. Bez tokenu serwer odmawia startu, a log mówi dlaczego.

    "remote": {
      "http": {
        "enabled": true,
        "bind": "0.0.0.0",
        "port": 7380,
        "token": "a-long-random-secret-of-your-own"
      }
    }

Klienci wysyłają token jako `Authorization: Bearer <token>`. API nie jest
szyfrowane. Trzymaj je w zaufanej sieci studia albo umieść za zwrotnym
proxy z HTTPS.

## Strony WWW {#web-pages}

Strona WWW serwowana z innego adresu może używać API tylko wtedy, gdy jej
origin (na przykład `https://studio.example`) jest wymieniony w
`cors_origins`. Żądania z innych stron są odrzucane, nawet na tym komputerze,
więc strona, którą akurat masz otwartą, nie może sterować odtwarzaczem. `"*"`
(dowolny origin) jest akceptowane tylko razem z tokenem.

## Co może zrobić klient {#what-a-client-can-do}

Klient może:

- odczytywać odtwarzacze, playlisty, utwory (z okładką i przebiegiem) oraz
  cartwall;
- odtwarzać, wstrzymywać, zatrzymywać, wyciszać, uruchamiać od początku i
  cofać się;
- wybrać następną pozycję (także tę na antenie: zagra jeszcze raz), odsłuchiwać wstępnie (odsłuch wstępny, który byłby słyszalny na antenie, gdy coś tam gra, jest odrzucany, chyba że żądanie zawiera `"force": true`; zob. dokumentację API) i przewijać (w zatrzymanym odtwarzaczu przewinięcie wybiera, skąd Play uruchomi następną pozycję, a przewinięcie przed jej cue-in zaczyna w cue-in);
- ustawiać głośności, tryby, stop po bieżącym oraz oznaczenia powtarzania i
  stopu po pozycji;
- odpalać, zatrzymywać i odsłuchiwać wstępnie carty oraz zmieniać pokazywaną
  stronę cartów;
- edytować: tworzyć, zmieniać nazwy i usuwać playlisty; dodawać utwór, który
  jest już wczytany, oraz usuwać, przenosić lub duplikować pozycje; tworzyć,
  zmieniać nazwy, zmieniać rozmiar i usuwać strony cartów oraz konfigurować
  cart (nazwa, typ, kolor, pętla, wyłączność) wczytanym utworem; ustawiać lub
  resetować markery; wyłączać utwór z [normalizacji głośności](loudness.md)
  albo ustawiać jego korektę.

- prowadzić [automatyzację](automation.md): kolumny **Ramówka** i
  **Wypełniacz muzyczny** są odtwarzaczami jak inne (`role` `log` i
  `music_fill`, bez numeru). Odtwarzaj w Ramówce uruchamia automatyzację;
  Pauza, Stop, Stop z wyciszeniem lub Stop po na niej ją zatrzymują, jak na
  ekranie. `GET /api/v1/automation` mówi, czy działa, co jest następne i
  kiedy zaczyna się kolejny blok; `GET /api/v1/automation/log` wymienia
  wiersze Ramówki z ich godzinami i stanami;
  `PUT /api/v1/automation/next` wybiera następny element Ramówki, a
  `DELETE` oddaje go zegarowi; `PUT /api/v1/automation/rotation` zmienia
  rotację, którą gra wypełniacz muzyczny; a `GET /api/v1/automation/as-run`
  podaje, co poszło na antenę, a co zostało pominięte dziś i wczoraj;
- edytować Ramówkę na dziś lub na późniejszą datę, jak na ekranie: dodawać
  utwory, kategorie lub wypełniacz muzyczny, usuwać lub przenosić elementy,
  oznaczać stałą godzinę, przenosić, dodawać, usuwać lub przywracać blok
  (`POST /api/v1/automation/log/<date>/edits`). Jak na ekranie, wiersz na
  antenie i wiersze przed nim nie mogą się zmienić.

Usunięcie tego, co jest na antenie, jest odrzucane, tak jak na ekranie.
Plików, które nie są jeszcze wczytane, nie można dodawać zdalnie: leżą na tym
komputerze, więc najpierw dodaj je tutaj.

Przycisk wyszarzony na ekranie jest odrzucany także zdalnie.

Odtwarzacz, którego wyjście Main jest [bit-perfect](bit-perfect.md#what-it-costs),
nadal działa zdalnie, z tymi samymi ograniczeniami co na ekranie: `play` i
`previous` przełączają od razu, bez przenikania, a jego głośność jest
utrzymywana na 100 %. Głośność poniżej 100 % jest odrzucana (`409`, z
przyczyną), a dokładnie 100 % jest przyjmowane. Każdy odtwarzacz podaje, czy
jego głośność jest utrzymywana (`fader_locked`).

Głośność wysłana jako położenie suwaka (`fader` w API, OSC `/volume`) to
położenie w skali samego suwaka na ekranie, od 0 (cisza) do 1 (0 dB): 0,9 to
około −2,5 dB, 0,8 około −5,3 dB, a 0,5 około −16 dB. Wcześniejsze wersje
używały innej skali (0,8 było −12 dB, 0,5 było −30 dB), więc skrypt napisany
dla nich ustawia teraz głośniejsze poziomy: sprawdź jego wartości.

Każdy utwór niesie swój pomiar głośności (`loudness`, `null` do czasu pomiaru)
i swoje ustawienie (`loudness_edit`: `excluded` i `trim_db`). Grający lub
wstrzymany odtwarzacz oraz każdy grający cart podają, z jakim wzmocnieniem
[normalizacji](loudness.md) wystartował ich utwór i dlaczego (`normalization`:
`gain_db` oraz `status`, na przykład `applied`, `not_measured` lub
`bit_perfect`). `PUT /api/v1/tracks/<id>/loudness` z
`{"excluded": false, "trim_db": -1.5}` zmienia ustawienie, tak jak okienko
**Głośność…**; korekta ponad maksymalną jest odrzucana (`409`, z przyczyną).
Same ustawienia normalizacji (włączenie, wartość docelowa, limity) zmienia się
tylko na tym komputerze. OSC i MIDI nie mają kontrolek głośności.

Pełna dokumentacja jest w [dokumentacji technicznej](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md).

Wypróbuj z terminala:

    curl -s http://127.0.0.1:7380/api/v1/players
    curl -s -X POST http://127.0.0.1:7380/api/v1/players/<id>/play
    curl -s http://127.0.0.1:7380/api/v1/automation

Nic zdalnego nie może samo wypuścić niczego na antenę po uruchomieniu:
automatyzacja czeka, aż ktoś naciśnie Odtwarzaj, na ekranie lub przez API.

## Aktualizacje na żywo {#live-updates}

Klient może śledzić zmiany na bieżąco, zamiast pytać w kółko.
`GET /api/v1/events` to strumień zdarzeń: najpierw cały stan, potem każda
zmiana odtwarzacza, playlisty, utworu lub cartwalla oraz czasy tego, co gra,
kilka razy na sekundę. Automatyzacja dodaje trzy: `automation` (zmienił się
jej stan), `log` (zmieniły się wiersze Ramówki, także przez sam zegar:
odczytaj Ramówkę ponownie) i `as_run` (kolejny element poszedł na antenę
lub został pominięty).

    curl -sN http://127.0.0.1:7380/api/v1/events

Strona WWW używa `EventSource`. Przeglądarki nie mogą tam wysłać tokenu jako
nagłówka, więc idzie w adresie: `/api/v1/events?token=<token>`.

## OSC {#osc}

OSC to zwykły protokół powierzchni sterujących, pulpitów oświetleniowych i
oprogramowania do sterowania pokazami. Włącz go przez `remote.osc.enabled`.
Nasłuchuje na porcie UDP 7381 tego komputera. Aby przyjmować pakiety z innych
komputerów, ustaw `remote.osc.bind` na `0.0.0.0` i wypisz ich adresy lub
podsieci w `remote.osc.allowed_sources` (na przykład `"192.168.1.0/24"`). OSC
nie ma hasła, więc trzymaj go w zaufanej sieci studia.

Odtwarzacze są numerowane 1, 2, 3… tak, jak pojawiają się na ekranie.
Kolumny **Ramówka** i **Wypełniacz muzyczny** (zob.
[Automatyzacja](automation.md)) nie mają numeru: to `/fauste/log/…` i
`/fauste/music/…`, z tymi samymi akcjami (`/fauste/log/play` uruchamia
automatyzację) oraz `stop-after-current` (1 włączone, 0 wyłączone).
Subskrybenci dostają też `/fauste/log/running` oraz godziny rozpoczęcia
następnego elementu i następnego bloku. Carty są numerowane na pokazywanej
stronie.

    oscsend localhost 7381 /fauste/player/1/play
    oscsend localhost 7381 /fauste/player/2/volume f 0.8
    oscsend localhost 7381 /fauste/cart/3/fire

Powierzchnia, która chce pokazywać stan (diody, nazwy, odliczania),
subskrybuje, a potem otrzymuje każdą wartość raz, a następnie tylko to, co
się zmienia. Gdy odtwarzacz lub przycisk carta znika (mniej odtwarzaczy,
mniejsza strona), jego adresy otrzymują raz pustą wartość, aby powierzchnia
je wyczyściła. Musi subskrybować ponownie w ciągu minuty
(`subscription_ttl_secs`), aby dalej otrzymywać:

    oscdump 9000 &
    oscsend localhost 7381 /fauste/subscribe i 9000

W odtwarzaczu, którego wyjście Main jest bit-perfect, komunikaty `/volume` są
odrzucane (log o tym wspomina), a odtwarzacz wysyła subskrybentom
`/volume-locked` 1 (w przeciwnym razie 0).

Subskrybent może wskazać dowolny port własnego adresu, a zachowywanych jest
do `max_subscribers`. Każdy, kto może wysyłać, może więc też subskrybować. To
kolejny powód, by trzymać OSC w zaufanej sieci.

`oscsend` i `oscdump` pochodzą z liblo (`liblo-tools` w Debianie i Ubuntu).
Pełna lista adresów jest w
[dokumentacji technicznej](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md#osc).

## Wszystkie ustawienia {#all-settings}

| Ustawienie | Domyślnie | Znaczenie |
|---|---|---|
| `remote.http.enabled` | `false` | Włącza API |
| `remote.http.bind` | `127.0.0.1` | Adres nasłuchu (adres IP) |
| `remote.http.port` | `7380` | Port (1024–65535) |
| `remote.http.token` | puste | Wymagany poza tym komputerem; co najmniej 16 znaków |
| `remote.http.cors_origins` | brak | Originy WWW, które mogą wywoływać API |
| `remote.http.request_timeout_ms` | `10000` | Najdłuższy czas, jaki może zająć żądanie |
| `remote.http.max_body_bytes` | `65536` | Największe ciało żądania |
| `remote.http.max_event_clients` | `16` | Strumienie zdarzeń na żywo naraz |
| `remote.osc.enabled` | `false` | Włącza OSC |
| `remote.osc.bind` | `127.0.0.1` | Adres nasłuchu |
| `remote.osc.port` | `7381` | Port UDP (1024–65535) |
| `remote.osc.allowed_sources` | ten komputer | Adresy lub podsieci, których pakiety są przyjmowane |
| `remote.osc.max_subscribers` | `16` | Subskrybenci naraz |
| `remote.osc.subscription_ttl_secs` | `60` | Subskrypcja nieodnowiona w tym czasie wygasa |
| `remote.events.position_interval_ms` | `250` | Jak często czasy są publikowane podczas odtwarzania |

Wartości spoza zakresu są poprawiane przy wczytywaniu pliku, a poprawka jest
zapisywana w logu.
