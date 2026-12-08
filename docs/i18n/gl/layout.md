# Disposición

Organiza a xanela principal para o teu turno: dálle aos reprodutores e á
cartucheira os tamaños que queiras, pon a cartucheira debaixo dos
reprodutores ou ao seu carón, oculta os paneis que non uses e maximiza un
durante un momento. A disposición gárdase coa sesión e volve no seguinte
inicio; unha instalación nova comeza con todos os reprodutores do mesmo ancho
e a cartucheira debaixo deles.

## Mostrar e ocultar paneis {#show-and-hide-panels}

As teselas da esquerda da barra superior, **Grella** e **Musicalizador** (a
[grella](automation.md#the-log-column) e o
[musicalizador](automation.md#the-music-fill), ocultos os dous ata que os
mostras), **P1** … **Pn** e **Cartucheira**, mostran que paneis están na
pantalla: unha tesela acesa está mostrada. Fai
clic nunha tesela para ocultar ou mostrar o seu panel. Con moitos
reprodutores, as teselas desprázanse cara aos lados (move a roda do rato
sobre elas) e o botón da disposición queda á vista. Os outros paneis toman o
sitio que queda libre, e un reprodutor mostrado de novo volve co seu ancho.

Ocultar só quita un panel da pantalla. Un reprodutor oculto segue
reproducindo, e a súa tecla numérica, o MIDI, a API remota, a súa xanela CUE
e a automatización seguen controlándoo. Unha tesela mostra o estado do seu
panel, estea este mostrado ou oculto: un punto vermello mentres un
reprodutor está en reprodución (ou a cartucheira mentres soa un cartucho) e
dúas barras ámbar, como un botón Pausa, mentres un reprodutor está en
pausa.

Ocultar un reprodutor limpa a súa pista seleccionada, así que **Delete** non
pode quitar unha pista que non ves. Os ficheiros soltados na xanela lonxe
dunha lista van ao último reprodutor que usaches, ou ao primeiro reprodutor
visible; con todos os reprodutores ocultos rexéitanse, e a barra de estado
dío.

A tesela **Biblioteca**, despois delas, abre e pecha a [xanela da
biblioteca](library.md), que flota sobre os paneis; non é un panel, así que
a regra da última tesela acesa de abaixo non lle afecta. Non se mostra nun
teléfono.

Sempre queda polo menos un panel mostrado: a última tesela acesa non se pode
premer. Mentres a cartucheira está oculta, o atallo que a pliega ou a
despliega non fai nada; fai clic en **Cartucheira** para mostrala.

## Cambiar o tamaño dos reprodutores {#resize-the-players}

Arrastra o oco entre dous reprodutores para pasar ancho dun ao outro. Os
outros reprodutores non se moven, e ningún reprodutor se fai máis estreito do
que precisan os seus controis. Fai dobre clic no oco para dar de novo o mesmo
ancho a todos os reprodutores.

Cando a xanela é demasiado estreita para todos os reprodutores mostrados no
seu mínimo, a fila de reprodutores desprázase cara aos lados, como sempre.

## Mover e cambiar o tamaño da cartucheira {#move-and-resize-the-cartwall}

A cartucheira está baixo os reprodutores, ou á esquerda ou á dereita da
xanela en toda a súa altura: escolle **Cartucheira abaixo**, **Cartucheira á
esquerda** ou **Cartucheira á dereita** no [menú da disposición](#the-layout-menu).
Baixo os reprodutores é tan alta como necesiten as súas filas, como máximo seis
décimos da altura entre a barra superior e a barra de estado; ao seu carón
ocupa tres décimos do ancho ao principio.

A cartucheira nunca é máis estreita ca a súa cabeceira (**Paralo todo**, o
seu título e unha lapela de páxina) nin ca as súas columnas de botóns no seu
mínimo. Cando a xanela é demasiado estreita para ela e para todos os
reprodutores mostrados no seu mínimo, a fila de reprodutores desprázase cara
aos lados.

Arrastra o oco entre a cartucheira e os reprodutores para facela máis grande
ou máis pequena: arriba ou abaixo cando está baixo os reprodutores, cara aos
lados cando está ao seu carón. Os reprodutores conservan o sitio que precisan
os seus controis. Fai dobre clic no oco para volver ao tamaño inicial: tan
alta como necesiten as súas filas baixo os reprodutores, tres décimos do
ancho ao seu carón. O tamaño gárdase coa disposición; mover a cartucheira
fai que comece de novo no seu tamaño inicial.

Cando cambias o tamaño da cartucheira, ou mentres está ao carón dos
reprodutores, os seus botóns medran para encherla; os nomes e os tempos
conservan o seu tamaño, no centro de cada botón. Un nome quebra entre as
súas palabras; unha palabra demasiado longa para o seu botón remata en
puntos suspensivos (…) en vez de partirse en liñas. Cando a cartucheira é
máis pequena do que precisan as súas filas e columnas cos botóns no seu
mínimo, desprázase.

Fai clic en **CARTUCHEIRA** para pregar a cartucheira. Baixo os reprodutores
só queda a súa cabeceira; ao seu carón convértese nunha franxa estreita da
altura da xanela, cunha frecha para despregala de novo e, mentres soa un
cartucho, un punto vermello. Despregada, recupera o seu tamaño. Mentres está
pregada, o oco ao seu carón non fai nada.

## Maximizar un panel {#maximize-a-panel}

A cabeceira de cada reprodutor, e a da cartucheira, remata con dous botóns
pequenos: **Ocultar** (un menos) e **Maximizar** (esquinas que apuntan cara
a fóra; **Restaurar**, esquinas que apuntan cara a dentro, no panel
maximizado). Pon o punteiro enriba para ver o nome. Aparecen atenuados
mentres a disposición está bloqueada, **Ocultar** no último panel mostrado, e
**Maximizar** cun só panel mostrado e nunha cartucheira pregada. As mesmas
dúas accións están no menú do clic dereito sobre o fondo da cabeceira (non
sobre un dos seus botóns):

- **Maximizar** dálle a ese panel todo o sitio: os outros paneis encollen ata
  o seu mínimo. É só por un momento e non se garda. **Restaurar** no mesmo
  menú remátao, e tamén o fan ocultar ou mostrar un panel, bloquear a
  disposición, mover a cartucheira, cambiar o número de reprodutores e
  arrastrar ou facer dobre clic nun oco entre paneis; os tamaños de antes
  volven. Unha cartucheira pregada non se pode maximizar, e pregar unha
  cartucheira maximizada remata a maximización.
- **Ocultar** oculta o panel, como fai a súa tesela na barra superior.

As cabeceiras de **Grella** e **Musicalizador** teñen un terceiro botón, unha
engrenaxe (**Axustes da automatización…** e **Axustes do musicalizador…**),
á esquerda dos outros dous: abre a [xanela Automatización ou
Musicalizador](automation.md#templates-and-days). A mesma entrada encabeza o
menú da súa cabeceira, e o menú dun clic dereito no seu mosaico da barra
superior, que funciona mentres a columna está oculta.

## O menú da disposición {#the-layout-menu}

O botón da disposición, á dereita das teselas, abre un menú con:

- **Cartucheira abaixo**, **Cartucheira á esquerda**, **Cartucheira á
  dereita**: onde está a cartucheira;
- **Bloquear a disposición**: mentres está marcado, nada cambia a disposición
  por accidente: as teselas, as outras entradas deste menú, os ocos entre os
  paneis e **Maximizar** e **Ocultar** das cabeceiras non fan nada. A
  reprodución, e pregar ou despregar a cartucheira, funcionan como de
  costume. O bloqueo gárdase coa disposición;
- **Igualar a largura dos reprodutores**: todos os reprodutores co mesmo
  ancho;
- **Restablecer a disposición**: volve á disposición dunha instalación nova.
