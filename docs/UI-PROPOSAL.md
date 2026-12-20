# Iskra Linux: przegląd UI/UX i propozycja wyglądu

Stan na 2026-12-19, obraz live arm64 zbudowany z `9cb0cf2`. Ten dokument to przegląd i propozycja.
Kod aplikacji i `DESIGN.md` nie są zmienione: najpierw wybierasz kierunek.

Cel: ktoś widzi jeden zrzut ekranu albo krótki film i prosi o ISO.

## 1. Co widziałem, a co tylko przeczytałem

**Widziałem na działającym systemie** (maszyna testowa QEMU bez akceleracji, 1280×800 przy skali
200%, czyli dokładnie rozmiar z `DESIGN.md` §8):

- start pendrive'a live: ekran startowy, pusta tapeta, panel, instalator;
- instalator: język, klawiatura, strefa czasowa, dysk (po polsku i po angielsku);
- ekran logowania zainstalowanego systemu;
- pulpit, górny pasek, pasek zadań, Hub (pusty i z kartami pracy), menu zasilania, kalendarz;
- Historię (pełny ekran);
- Writer, Grid, Stage, Zdjęcia, Odtwarzacz, PDF, Ustawienia, Pliki (COSMIC), terminal (COSMIC).

**Widziałem na starszych zrzutach z repozytorium**, nie na żywo: stronę „Szybka instalacja"
(`scratch/vm-p14s`, z 19 grudnia) i Hub z kartami (`docs/media/iskra-linux-desktop.jpg`).

**Nie udało się złapać** (emulacja rysuje ekran z kilkunastosekundowym opóźnieniem): przełącznik
okien Alt+Tab, szybkie ustawienia, lista „Wszystkie programy", wyszukiwanie w Hubie, Chromium,
COSMIC Settings, Sterowniki, Iskra Run. O nich niczego tu nie oceniam.

**Dwie rzeczy do sprawdzenia na prawdziwym sprzęcie**, bo mogą być błędami, a mogą być skutkiem
emulacji:

- Powiadomienie: system przyjął testowe powiadomienie (dostało numer), ale przez 40 sekund nic nie
  pojawiło się na ekranie. (Sprostowanie: powiadomienia działają, patrz rozdział 9.)
- Blokada ekranu: po poleceniu blokady (`loginctl lock-sessions`) przez 45 sekund ekran blokady się
  nie pojawił.

**Tylko z kodu:** tłumaczenie powłoki (`apps/iskra-desktop/src/i18n.rs`), przełącznik górnego paska
i rozmycia (`config.rs`, `blur.rs`), skróty klawiszowe (`linux/files/.../Shortcuts`), domyślne
rozmiary okien (`style::settings`).

Uwaga o zainstalowanym obrazie testowym: miał pulpit z 12 grudnia, więc użyłem go tylko do ekranu
logowania. Resztę oglądałem na świeżym obrazie live. Powłoki po polsku nie widziałem na żywo
(obraz live startuje po angielsku), tłumaczenie jest w kodzie.

Wszystkie zrzuty: `docs/media/ui-review/`. Makiety: `docs/media/ui-proposal/`.

## 2. Odpowiedzi na dwa znane problemy

**Pusty szary ekran przy starcie live: to prawdziwy problem, nie tylko ustawienie UTM.**
Po ekranie startowym widać samą tapetę, bez paska i bez okna
([zrzut](media/ui-review/02-live-empty.jpg)). Potem pojawia się pasek, a instalatora dalej nie ma
([zrzut](media/ui-review/03-live-panel-no-installer.jpg)). W emulacji trwało to ponad minutę; na
prawdziwym sprzęcie będzie krócej, ale kolejność jest ta sama. Tapeta jest w górnych dwóch
trzecich prawie jednolicie ciemnoszara, więc ten stan wygląda jak „nic się nie stało".
Przyczyny w kodzie: `linux/files/usr/lib/iskra/session-start` uruchamia instalator jednym
poleceniem `iskra-install &` na końcu, bez ponawiania, a ekran startowy (`iskra-splash`) znika,
zanim pojawi się pierwsze okno. Jeśli instalator się nie narysuje (a w UTM proces działał bez
okna), zostaje pusta tapeta bez żadnej wskazówki.

**Zła tapeta na ekranie logowania: potwierdzone.** Ekran logowania pokazuje fabryczną tapetę
COSMIC (kosmos z orbitami), nie tapetę Iskry ([zrzut](media/ui-review/08-login.jpg)). W obrazie
jest cały katalog `/usr/share/backgrounds/cosmic`, a tapeta Iskry jest ustawiona tylko w
`/etc/skel` użytkownika, nie dla konta `cosmic-greeter`. Do tego zegar i data są w całości
pomarańczowe, pole ma napis „Password:" po angielsku w polskim systemie, a pod zegarem jest osiem
okrągłych ikon bez podpisów.

## 3. Ustalenia, od najważniejszych

Każde ma zrzut i plik, z którego wynika.

### Pierwsze wrażenie

1. **Start live wygląda na pusty.** Opis wyżej. Pliki: `linux/files/usr/lib/iskra/session-start`,
   `apps/iskra-splash`.
2. **Tapeta nie robi wrażenia.** To prawie czarny prostokąt z cienką kreską i słabą poświatą na
   dole ([zrzut](media/ui-review/02-live-empty.jpg)). Na zrzucie ekranu z otwartym oknem nie widać
   jej wcale. To najtańsza rzecz do poprawy i najbardziej widoczna. Plik:
   `linux/files/usr/share/backgrounds/iskra/dusk.png`.
3. **Ekran logowania jest obcy.** Opis wyżej. Pliki: `linux/build-image.sh` (pakiet
   `cosmic-greeter`, katalog tapet), motyw COSMIC w `linux/files/etc/skel/.config/cosmic`.
4. **Instalator jest oknem w oknie.** Karta instalatora leży w zmaksymalizowanym oknie z pustym
   paskiem tytułu, a wokół są jeszcze górny pasek z obciążeniem procesora i pasek zadań
   ([zrzut](media/ui-review/04-installer-first.jpg)). Pierwszy ekran systemu pokazuje więc
   „CPU 97%, cosmic-comp 100%". Plik: `apps/iskra-install/src/gui.rs`.

### Codzienna praca

5. **Okna nie mieszczą się na ekranie 1280×800.** Writer otwiera się większy niż ekran i wystaje
   poza prawą i dolną krawędź, a przycisków zamykania nie widać
   ([zrzut](media/ui-review/11-writer.jpg)). Grid, Stage, PDF, Zdjęcia i Odtwarzacz wchodzą pod
   górny pasek i pod pasek zadań ([Grid](media/ui-review/12-grid.jpg),
   [Zdjęcia](media/ui-review/10-photos.jpg)). Przyczyna: stałe rozmiary startowe 1180×780,
   1180×880 i 1280×820, a wolnego miejsca jest 1280×716. Pliki: `apps/iskra-photos/src/style.rs`
   (`settings`), `apps/iskra-writer/src/ui/mod.rs:49`, `apps/iskra-pdf/src/main.rs:42`.
6. **Dwa paski zabierają 84 px z 800.** Górny pasek pokazuje nazwę aplikacji, wykres procesora,
   pamięć i najbardziej zajęty proces. Osobie z Windows mówi to niewiele, a napis
   „cosmic-comp 100%" niepokoi. Plik: `apps/iskra-desktop/src/main.rs` (`top_bar`),
   `config.rs` (`top_bar: true`).
7. **(Błędne, patrz sprostowanie przy zmianie 10: aplikacje mają polskie napisy, a nośnik live
   po prostu startuje po angielsku.)** ~~Aplikacje Iskry są po angielsku w polskim systemie.~~ Writer, Grid, Stage, Zdjęcia,
   Odtwarzacz, PDF i Ustawienia mają angielskie napisy
   ([Ustawienia](media/ui-review/14-settings.jpg), [Stage](media/ui-review/13-stage.jpg)). Po
   polsku są tylko instalator i powłoka. Dla osoby odchodzącej z Windows to powód, żeby zamknąć
   laptopa. Pliki: `src/` każdej aplikacji (wzór: `apps/iskra-install/src/gui.rs`, funkcja `t`).
8. **Katalog domowy jest pusty.** Jest w nim tylko „Desktop": nie ma Dokumentów, Pobranych,
   Obrazów ani Muzyki ([zrzut](media/ui-review/16-files-home.jpg)). Odtwarzacz każe wtedy wkładać
   pliki do `/home/iskra/Music` ([zrzut](media/ui-review/18-player.jpg)). Plik:
   `linux/files/etc/skel`.
9. **Pasek zadań nie ma przypiętych programów.** Pokazuje tylko otwarte okna, więc po starcie jest
   pusty. W Windows przeglądarka i pliki są zawsze pod ręką; tu każde uruchomienie to dwa
   kliknięcia przez Hub. Plik: `apps/iskra-desktop/src/main.rs` (`tiles`).
10. **Dwie aplikacje ustawień.** „Ustawienia" Iskry mają sześć stron, a Wi‑Fi, ekran, dźwięk i
    konta są za przyciskiem „COSMIC Settings" ([zrzut](media/ui-review/14-settings.jpg)). Górny
    pasek podpisuje okno Iskry jako „COSMIC Settings". W Hubie przypięte są „COSMIC Settin..."
    (ucięte) i „Text Editor" ([zrzut](media/ui-review/09-hub.jpg)). Pliki:
    `apps/iskra-desktop/src/main.rs:44` (`PINNED`), `apps/iskra-settings`.

### Spójność

11. **Trzy różne paski tytułu.** Aplikacje Iskry mają pusty pasek 40 px nad własnym paskiem
    narzędzi, Ustawienia mają tytuł na środku, Pliki i terminal mają menu „File Edit View".
    To znana luka z `DESIGN.md` §4 (przyciski okna rysuje libcosmic).
12. **Pomarańczowy jest wszędzie w aplikacjach COSMIC.** W Plikach pomarańczowe są menu, ikony
    nagłówka i nazwa katalogu ([zrzut](media/ui-review/15-files-root.jpg)); na ekranie logowania
    cały zegar. `DESIGN.md` mówi: akcent oznacza jedną najważniejszą rzecz. Aktywne okno ma też
    pomarańczową ramkę dookoła, co przy kilku oknach wygląda ciężko. Plik: motyw w
    `linux/files/etc/skel/.config/cosmic/com.system76.CosmicTheme.Dark*`.
13. **Ikony były z trzech rodzin.** Kolorowe ikony COSMIC w Hubie, szare kafelki w pasku zadań i
    cienkie ikony w aplikacjach. Tym zajmuje się już sesja „Iskra app icons"; w makietach użyłem
    jej ikon.
14. **Grid ma pasek samych ikon bez podpisów** ([zrzut](media/ui-review/12-grid.jpg)), a Writer
    ma wstążkę wysoką na 200 px ([zrzut](media/ui-review/11-writer.jpg)). To dwie skrajności w
    jednym pakiecie biurowym.

### Drobne

15. Instalator pokazuje `/dev/zram0` jako „Dysk 3 GB" ([zrzut](media/ui-review/06-installer-disk.jpg)).
    Plik: `apps/iskra-install/src/lib.rs`.
16. Menu zasilania i kalendarz przyklejają się do krawędzi ekranu i mają kwadratowe rogi
    ([menu](media/ui-review/24-power-menu.jpg), [kalendarz](media/ui-review/22-calendar.jpg)), a Hub
    ma zaokrąglone i odstęp. `DESIGN.md` §5: panele 24 px od krawędzi, promień 20.
    Plik: `apps/iskra-desktop/src/main.rs` (`power_menu`, `calendar`, `POPUP_R`).
17. Historia ma dobre karty z miniaturami, ale sama oś czasu to cienki, prawie pusty pasek na górze
    ([zrzut](media/ui-review/21-history.jpg)). Najmocniejsza funkcja systemu wygląda jak lista.
    Plik: `apps/iskra-history/src/overlay.rs`.
18. Terminal jest półprzezroczysty i tekst miesza się z tapetą
    ([zrzut](media/ui-review/17-terminal.jpg)). Plik:
    `linux/files/etc/skel/.config/cosmic/com.system76.CosmicTerm/v1/opacity`.

### Co jest dobre i zostaje

Ekran startowy z jedną iskrą. Układ Huba: pasek pytań, „wróć do pracy", przypięte, podpowiedzi AI.
Puste stany w Zdjęciach i PDF (ikona, tytuł, jeden przycisk). Polska strona „Szybka instalacja" z
wykrytym sprzętem. Paleta grafitowa i jeden akcent. Karty Historii z prawdziwymi miniaturami.

## 4. Trzy kierunki

Te same cztery sceny w każdym: pulpit z oknami, Hub, Writer, pierwsza strona instalatora.

### A. „Żar": dzisiejszy wygląd doprowadzony do końca (polecam)

Grafit i jeden żar, ale bez tego, co dziś przeszkadza.

- Jeden pasek na dole, 52 px, półprzezroczysty z rozmyciem. Po lewej iskra, potem przypięte i
  otwarte programy (otwarte mają podpis), po prawej Historia, zasobnik i zegar po polsku.
  Górny pasek znika; obciążenie procesora przechodzi do zasobnika.
- Nowa tapeta „Żar": krawędź planety o zmierzchu, światło za horyzontem i jedna iskra. Widać ją
  też spod okien.
- Okna: tytuł i stan dokumentu w jednym pasku z przyciskami, bez pustego pasa. Aktywne okno ma
  jaśniejszą ramkę i lekki cień, nie pomarańczową obwódkę.
- Hub szerszy (660 px), dwanaście przypiętych programów z nowymi ikonami, karty „Wróć do pracy" z
  miniaturą i stanem.
- Instalator na cały ekran, bez pasków. Trzy obietnice po lewej, język i trzy przyciski po prawej,
  w tym „Wypróbuj bez instalacji".

![Pulpit A](media/ui-proposal/a-desktop.jpg)
![Hub A](media/ui-proposal/a-hub.jpg)
![Writer A](media/ui-proposal/a-writer.jpg)
![Instalator A](media/ui-proposal/a-install.jpg)

### B. „Świt": jasny, ciepły, z pływającym dokiem

Papierowe, kremowe powierzchnie, ciemny tekst, ten sam żar. Programy są w pływającym doku na
środku, zegar i zasobnik w osobnej wyspie, Hub otwiera się na środku.

- Mocne strony: wygląda świeżo i przyjaźnie, zupełnie inaczej niż „ciemny Linux dla hakerów".
  Dokumenty i zdjęcia dobrze wyglądają na jasnym tle.
- Słabe strony: dok na środku to układ macOS i Windows 11, więc łatwo o zarzut kopiowania. Dok
  bez podpisów łamie zasadę z `DESIGN.md` („okna mają podpisy"). Jasny motyw trzeba dopracować w
  każdej aplikacji od zera, bo dziś wszystko jest projektowane na ciemno.

![Pulpit B](media/ui-proposal/b-desktop.jpg)
![Hub B](media/ui-proposal/b-hub.jpg)
![Writer B](media/ui-proposal/b-writer.jpg)
![Instalator B](media/ui-proposal/b-install.jpg)

### C. „Noc": pasek zadań jest osią czasu

Czarne niebo, szklane okna z rozmyciem. Zamiast paska zadań jest oś dzisiejszego dnia: kolorowe
odcinki pokazują, co robiłaś, a otwarte programy stoją w punkcie „teraz". Hub jest paletą poleceń
na środku ekranu.

- Mocne strony: nikt inny tak nie wygląda. Historia, czyli wyróżnik Iskry, jest widoczna cały czas.
- Słabe strony: osoba z Windows nie znajdzie tu paska zadań ani menu Start. Szkło i trzy kolory
  aktywności w stałym widoku łamią `DESIGN.md` (jeden akcent, bez szkła). Stała oś wymaga, żeby
  Historia nagrywała zawsze, a część osób ją wyłączy.

![Pulpit C](media/ui-proposal/c-desktop.jpg)
![Hub C](media/ui-proposal/c-hub.jpg)
![Writer C](media/ui-proposal/c-writer.jpg)
![Instalator C](media/ui-proposal/c-install.jpg)

### Dlaczego A

- Trafia w cel projektu: osoba z Windows od razu wie, gdzie kliknąć, a mimo to nie wygląda jak
  Windows.
- Jest najbliżej tego, co już działa. Większość zmian to ustawienia, tapeta i układ, nie nowe
  aplikacje.
- Nie łamie `DESIGN.md`, tylko go domyka.
- Z B warto później wziąć jasny motyw jako „tryb dzienny" (przełącznik już jest w Ustawieniach).
  Z C warto wziąć oś czasu, ale tam, gdzie jej miejsce: w Historii.

## 5. Moment „wow": Cofnij czas

Jeden obraz, po którym ludzie proszą o ISO: przesuwasz suwak po swoim dniu i komputer wraca do
tamtej chwili. Okna, karty przeglądarki i wersja pliku sprzed pomyłki.

![Cofnij czas](media/ui-proposal/a-rewind.jpg)

Dlaczego to da się zbudować na tym, co już jest:

- Historia nagrywa okna z miniaturami i umie je przywracać (`history_restore`, „Restore all" już
  jest na ekranie Historii).
- Kopie `/home` powstają co godzinę i jest polecenie przywrócenia pliku (`snapshot_restore`), które
  zachowuje obecną wersję.
- Kopie systemu przed każdą aktualizacją i cofanie (`snapshot_rollback`) działają.
- Pasek pytań z AI już istnieje („Kiedy ostatnio widziałam starą wycenę?" to `history_search`).

Nowa jest tylko jedna rzecz: ekran, który łączy te trzy źródła na jednej osi. To pokrywa się z
planowanym P13 „Rewind" w `docs/SONNET-PLAN.md`. Film na stronę: 15 sekund, bez słów.

Ograniczenie, które trzeba powiedzieć uczciwie: plik wraca do stanu z pełnej godziny, nie z
dowolnej minuty, dopóki kopie są co godzinę.

## 6. Lista zmian dla kierunku A

Rozmiar: mała (do pół dnia), średnia (1–3 dni), duża (tydzień i więcej).

| # | Zmiana | Pliki | Rozmiar |
|---|---|---|---|
| 1 | Nowa tapeta „Żar" (pulpit, logowanie, blokada) | `linux/files/usr/share/backgrounds/iskra/` | mała |
| 2 | Górny pasek domyślnie wyłączony; obciążenie w zasobniku | `apps/iskra-desktop/src/config.rs`, `main.rs` (`top_bar`, `processes`) | mała |
| 3 | Okna startują w rozmiarze, który mieści się na ekranie (najwyżej wolne miejsce minus margines) | `apps/iskra-photos/src/style.rs` (`settings`), `apps/iskra-writer/src/ui/mod.rs`, `apps/iskra-pdf/src/main.rs` | mała |
| 4 | Ekran logowania i blokady: tapeta Iskry, biały zegar, usunięte tapety COSMIC | `linux/build-image.sh`, `linux/x86_64/build-image.sh`, motyw w `linux/files` | mała do średniej |
| 5 | Foldery Dokumenty, Pobrane, Obrazy, Muzyka, Wideo w nowym koncie, z zakładkami w Plikach | `linux/files/etc/skel` (same pliki, bez nowego pakietu) | mała |
| 6 | Start live bez pustego ekranu: ekran startowy zostaje do pierwszego okna, instalator jest wznawiany | `linux/files/usr/lib/iskra/session-start`, `apps/iskra-splash` | średnia |
| 7 | Instalator na cały ekran, bez pasków, z „Wypróbuj bez instalacji" | `apps/iskra-install/src/gui.rs`, `session-start` | średnia |
| 8 | Przypięte programy w pasku zadań; otwarte z podpisem | `apps/iskra-desktop/src/main.rs` (`tiles`, `panel`) | średnia |
| 9 | Hub: 660 px, 12 przypiętych, Ustawienia Iskry zamiast COSMIC, menu zasilania przy Hubie | `apps/iskra-desktop/src/main.rs` (`hub`, `PINNED`, `power_menu`, `calendar`) | średnia |
| 10 | ~~Polskie napisy we wszystkich aplikacjach Iskry~~ **Sprostowanie 2026-12-20:** aplikacje mają już polskie napisy (`i18n.rs` w każdej) i biorą język z `/etc/locale.conf`. Oglądałem je na nośniku live, który startuje po angielsku, stąd błędny wniosek. Do zrobienia zostają tylko pojedyncze braki, jeśli wyjdą w teście po polsku. | `i18n.rs` w aplikacjach | mała |
| 11 | Akcent tylko tam, gdzie trzeba: neutralne menu i nagłówki COSMIC, cienka ramka aktywnego okna | `linux/files/etc/skel/.config/cosmic/com.system76.CosmicTheme.Dark*` | mała |
| 12 | Jeden pasek tytułu z narzędziami w aplikacjach Iskry | `apps/iskra-photos/src/style.rs`, każda aplikacja | średnia; **częściowo wymaga łatki libcosmic** |
| 13 | Przyciski okna 40 px i czerwone zamykanie | libcosmic | **wymaga łatki libcosmic** (znana luka z `DESIGN.md`) |
| 14 | Writer: wstążka w jednym rzędzie; Grid: podpisy przy najważniejszych narzędziach | `apps/iskra-writer/src/ui`, `apps/iskra-grid/src` (sam wygląd, bez nowych funkcji) | średnia |
| 15 | Ekran „Cofnij czas" w Historii | `apps/iskra-history/src/overlay.rs`, `apps/iskra-agent` | duża |
| 16 | Najczęstsze ustawienia (Wi‑Fi, ekran, dźwięk) w Ustawieniach Iskry | `apps/iskra-settings` | duża |
| 17 | Instalator nie pokazuje `zram` jako dysku | `apps/iskra-install/src/lib.rs` | mała |
| 18 | Terminal nieprzezroczysty | `linux/files/etc/skel/.config/cosmic/com.system76.CosmicTerm/v1/opacity` | mała |
| 19 | „Tryb dewelopera": wskaźnik CPU i pamięci w zasobniku, panel „Ten komputer" z procesami (kod z górnego paska) | `apps/iskra-desktop/src/main.rs` (`processes`, `panel`), `procs.rs`, `config.rs`, `apps/iskra-settings` | mała |
| 20 | Panel: otwarte porty na `localhost`, kliknięcie otwiera przeglądarkę | `apps/iskra-desktop/src/procs.rs` | mała |
| 21 | Panel: kontenery (lista, start, stop, logi, terminal w środku), czytane z polecenia `podman` albo `docker`, jeśli jest zainstalowane | `apps/iskra-desktop/src`, narzędzia w `apps/iskra-agent` | średnia |

Co wymaga łatek, a co nie:

- **cosmic-comp:** nic z tej listy. Rozmycie pod paskiem i panelami już działa
  (`apps/iskra-desktop/src/blur.rs`), ramka aktywnego okna to ustawienie motywu.
- **libcosmic:** punkty 12 (częściowo) i 13. Bez łatki da się schować tytuł i zmniejszyć pusty
  pas, ale nie zmienić samych przycisków okna.
- **cosmic-greeter:** punkt 4 zakładam jako konfigurację. Jeśli układ ekranu logowania (osiem ikon,
  napis „Password:") ma się zmienić, to już łatka albo własny ekran; tego nie sprawdzałem.

### Pięć zmian, które dają najwięcej za najmniej

1. **Nowa tapeta** (1). Zmienia każdy zrzut ekranu.
2. **Górny pasek wyłączony** (2). Jedna wartość domyślna; znika „CPU 97%" z pierwszego ekranu.
3. **Okna mieszczą się na ekranie** (3). Dziś Writer otwiera się ucięty.
4. **Ekran logowania z tapetą Iskry i białym zegarem** (4).
5. **Foldery w katalogu domowym** (5).

Po tych pięciu pulpit jest gotowy do zdjęć na stronę. Następne w kolejce: 6, 7 i 8.

## 7. Panel dla deweloperów (dopisane 2026-12-20)

Jeden przełącznik „Tryb dewelopera" w Ustawieniach, domyślnie wyłączony. Po włączeniu w zasobniku
jest mały wskaźnik procesora i pamięci, a kliknięcie otwiera panel „Ten komputer".

![Panel dewelopera](media/ui-proposal/a-dev.jpg)

- **System:** procesor, pamięć, dysk, temperatura i najcięższe procesy z „Zakończ". To obecny kod
  górnego paska w nowym miejscu.
- **Kontenery:** nazwa, obraz, port, zużycie; logi, terminal w środku, stop i start.
- **Otwarte porty:** co nasłuchuje na `localhost`, z otwarciem w przeglądarce.
- **Pasek pytań:** „Pokaż logi sklep-api z ostatnich 5 minut" trafia do asystenta.

Podmana ani Dockera nie ma dziś w obrazie. Panel czyta je, jeśli użytkownik sam je zainstaluje;
sekcja kontenerów jest wtedy widoczna, a bez nich znika. Dołożenie Podmana do obrazu to nowy
pakiet i osobna decyzja. Widżetów przypinanych do pulpitu nie proponuję: zasłaniają je okna.

## 8. Iskra AI a ChatGPT Skydive (sprawdzone w wątku pobocznym 2026-12-20)

Opis Skydive pochodzi ze stron OpenAI i z prasy; sam go nie uruchamiałem. To tryb aplikacji
ChatGPT na komputer: mówisz albo piszesz, a model ogląda ekran na żywo i sam klika, pisze i
przewija, także wtedy, gdy jeszcze mówisz. Ruch myszą go zatrzymuje. Według relacji obraz ekranu
i dźwięk idą do chmury OpenAI, a tryb wymaga płatnego planu.

| Skydive | Iskra dziś |
|---|---|
| Widzi ekran, klika, pisze, przewija, przełącza programy | Jest: `screenshot`, `pointer_click`, `type_text`, `press_keys`, `scroll`, `window_action`, `launch_app` w `apps/iskra-agent/src/main.rs`; pętla w `apps/iskra-desktop/src/ai.rs` |
| Polecenia pisane | Jest (Hub) |
| Polecenia głosem | Częściowo: dyktowanie lokalnym Whisperem (`iskra-voice`); rozmowa z asystentem jest w planie (T11.2) |
| Obraz na żywo, działanie w trakcie mówienia, przerywanie w pół ruchu | Nie ma. Iskra działa krok po kroku, z jednego zrzutu na krok |
| Ustąpienie, gdy ruszysz myszą; Stop albo dwa razy Esc | Nie znalezione w kodzie; do zrobienia |
| Wskazywanie i rysowanie po ekranie | Nie ma i nie ma w planie; potrzebna warstwa w powłoce |

Czego Skydive nie ma, a Iskra ma: działanie w całości na komputerze albo u europejskiego
dostawcy, narzędzia do samych aplikacji (pewniejsze niż klikanie po pikselach), Historię i kopie
z cofaniem jako narzędzia asystenta.

Najkrótsza droga do „jak Skydive": P11 z planu (T11.1, T11.2), przycisk Stop z ustępowaniem przy
ruchu myszy i widoczny znacznik „Iskra pracuje". Szybkość Skydive wymaga modelu czasu
rzeczywistego w chmurze; lokalny model zrobi to samo wolniej, krok po kroku.

## 9. Co zbudowano (kierunek A, partia 1, 2026-12-20)

Zmiany 1–9, 11, 17 i 18 z listy są w gałęzi `claude/ui-ux-review-c7f7ec`. Obraz live z tej gałęzi
został zbudowany i uruchomiony w testowej maszynie (QEMU, arm64); zrzuty „przed i po" są w
`media/ui-proposal/po/`.

Widziane na działającym systemie:
- start live: tapeta, pasek z przypiętymi programami, potem instalator na pełnym ekranie z
  „Wypróbuj bez instalacji"; instalator, Hub, Writer, Zdjęcia i Pliki po polsku;
- instalacja na pusty dysk (po polsku) i start zainstalowanego systemu: polskie foldery domowe
  (Dokumenty, Obrazy, Pobrane…), nowa tapeta, przypięte programy;
- ekran blokady na zainstalowanym systemie: działa, z tapetą „Żar" i białym zegarem;
- menu i nagłówki Plików COSMIC są neutralne, nie pomarańczowe.

Co wyszło w testach:
- **Powiadomienia działają; wcześniejszy wniosek „to błąd" był mój i błędny.** Zwykłe
  powiadomienie znika po 5 s, a zrzut robiłem później. Powiadomienie pilne (nie znika samo)
  rysuje się u góry ekranu ([zrzut](media/ui-proposal/po/10-powiadomienie.jpg)). Zwykłego nie
  złapałem na zrzucie: emulacja jest za wolna na 5 sekund. Nic nie trzeba było naprawiać.
- **Blokada na nośniku live nic nie pokazuje, bo konto live ma puste hasło**: ekran blokady od razu
  się odblokowuje („has blank password; authenticated without it"). Na zainstalowanym systemie działa.
- **Ekran logowania przed pierwszym logowaniem** pokazuje obraz COSMIC wbudowany w
  `cosmic-greeter` (podmiana pliku w `/usr/share/backgrounds/cosmic` nic nie zmienia). Bez łatki
  da się to obejść: instalator przekazuje nowemu kontu zapis tapety z sesji live. Kod jest i testy
  przechodzą, ale tej ścieżki nie widziałem jeszcze w maszynie (wymaga kolejnej, dwugodzinnej
  instalacji). Napis „Password:" po angielsku zostaje: to tekst `cosmic-greeter`.
- **Writer otwierał się w rozmiarze 852×496 zamiast 1180×720. Naprawione.** `cosmic-comp`
  zmniejsza nowe okno do 2/3 wolnego ekranu, gdy program nie poda największego rozmiaru okna.
  Wspólne ustawienia (`style::settings`) teraz go podają i Writer z nich korzysta
  ([zrzut](media/ui-proposal/po/9-writer-rozmiar.jpg)). Przy 1180 px ostatnia grupa wstążki
  („Editing") nadal jest ucięta: to punkt 14.
- **Pliki COSMIC nadal wchodzą pod pasek zadań**: rozmiar ich okna ustawia sam program.
- **Pusty ekran przy starcie live:** instalator czytał dyski (`lsblk`) przed pokazaniem okna; teraz
  czyta je po otwarciu okna i jest wznawiany, gdy padnie. Nie umiem potwierdzić, że to była
  przyczyna szarego ekranu w UTM: w mojej maszynie okno pojawiało się zawsze, tylko późno.
- Pasek tytułu instalatora na pełnym ekranie usunąłem po zbudowaniu obrazu: przechodzi testy, nie
  ma go na zrzutach.

## 10. Czego nie proponuję

- Nowych funkcji w Writerze, Gridzie i Stage (są wstrzymane na v1). Punkt 14 to sam układ.
- Nowych pakietów w C. Foldery użytkownika robię plikami w `skel`, nie przez `xdg-user-dirs`.
- Zmian w ikonach aplikacji: to praca sesji „Iskra app icons".
