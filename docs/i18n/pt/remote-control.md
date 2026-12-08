# Controlo remoto

O Fauste Player pode ser lido e operado pela rede através de uma API HTTP,
com atualizações em direto, e através de OSC. Uma página web, uma aplicação
de telemóvel, a automação de uma estação ou uma superfície de controlo podem
usá-los. Está **desativado** até o ativar e, no início, só responde neste
computador.

## Ativar {#turning-it-on}

![Definições, Remoto: a API HTTP ativada e à escuta neste computador, e o OSC desativado](../../images/guide/settings-remote.png)

Abra **Definições → Remoto** e assinale **Permitir o controlo remoto por
HTTP** (ou **Permitir o controlo por OSC**). A linha por baixo de cada
interruptor diz se o servidor está à escuta, e onde, ou porque não arrancou.
As alterações aplicam-se de imediato; não é preciso reiniciar. Um campo de
texto (um endereço, o token, uma lista) aplica-se quando o deixa, abre outra
secção ou fecha as Definições; um valor que ainda não é válido mantém o que
está em uso, e Esc cancela o que escreveu.

Também pode editar o `config.json` com o Fauste Player fechado (ver
[Dados e cópias de segurança](data-and-backups.md) para saber onde está).
Dentro do objeto `"config"`, defina `remote.http.enabled` como `true`:

    {
      "schema_version": 1,
      "config": {
        …
        "remote": {
          "http": { "enabled": true }
        }
      }
    }

Fica à escuta em `http://127.0.0.1:7380`. Iniciá-lo nunca toca nada; só os
pedidos atuam.

## Escutar na rede do estúdio {#listening-on-the-studio-network}

Para lhe aceder a partir de outros computadores, defina `bind` como
`0.0.0.0` (ou um dos endereços deste computador) e defina um **token** de
pelo menos 16 caracteres. Em Definições → Remoto, **Gerar** cria um token
aleatório longo. Fica oculto até premir **Mostrar**, e **Copiar** põe-no na
área de transferência para o cliente. Sem um token, o servidor recusa-se a
arrancar, e o registo diz porquê.

    "remote": {
      "http": {
        "enabled": true,
        "bind": "0.0.0.0",
        "port": 7380,
        "token": "a-long-random-secret-of-your-own"
      }
    }

Os clientes enviam o token como `Authorization: Bearer <token>`. A API não
é cifrada. Mantenha-a numa rede de estúdio de confiança, ou ponha-a atrás de
um proxy inverso com HTTPS.

## Páginas web {#web-pages}

Uma página web servida a partir de outro endereço só pode usar a API se a sua
origem (por exemplo, `https://studio.example`) estiver listada em
`cors_origins`. Os pedidos de outras páginas são recusados, mesmo neste
computador, por isso uma página que por acaso tenha aberta não possa
controlar o leitor. `"*"` (qualquer origem) só é aceite juntamente com um
token.

## O que um cliente pode fazer {#what-a-client-can-do}

Um cliente pode:

- ler os leitores, as listas, as faixas (com capa e forma de onda) e a
  cartucheira;
- tocar, pausar, parar, fazer fade, reiniciar e recuar;
- escolher a entrada seguinte (também a entrada no ar: toca mais uma vez),
  pré-escutar (uma pré-escuta que se ouviria no ar enquanto algo toca aí é
  recusada, a menos que o pedido diga `"force": true`; ver a referência da
  API) e procurar (num leitor parado, uma procura escolhe onde o Play
  inicia a entrada seguinte, e uma procura antes do seu cue-in começa no
  cue-in);
- definir volumes, modos, stop no fim da faixa atual e as marcas de repetir e
  de parar após a faixa de uma entrada;
- disparar, parar e pré-escutar cartuchos, e mudar a página de cartuchos
  visível;
- editar: criar, renomear e eliminar listas; adicionar uma faixa que já está
  carregada e remover, mover ou duplicar entradas; criar, renomear,
  redimensionar e eliminar páginas de cartuchos, e configurar um cartucho com
  uma faixa carregada (nome, tipo, cor, ciclo, exclusivo); definir ou repor
  marcadores; excluir uma faixa da [normalização do loudness](loudness.md) ou
  ajustá-la.

- conduzir a [automatização](automation.md): as colunas **Grelha** e
  **Musicalizador** são leitores como os outros (`role` `log` e
  `music_fill`, sem número). Reproduzir na Grelha põe a automatização a
  funcionar; Pausa, Stop, Stop com fade ou Stop no fim nela param-na, como
  no ecrã. `GET /api/v1/automation` diz se está a funcionar, o que vem a
  seguir e quando começa o bloco seguinte; `GET /api/v1/automation/log`
  lista as linhas da Grelha com as suas horas e estados;
  `PUT /api/v1/automation/next` escolhe o elemento seguinte da Grelha e
  `DELETE` devolve-o ao relógio; `PUT /api/v1/automation/rotation` altera a
  rotação que o musicalizador reproduz; e `GET /api/v1/automation/as-run`
  dá o que foi para o ar e o que se perdeu hoje e ontem;
- editar a Grelha de hoje ou de uma data posterior, como no ecrã: adicionar
  faixas, categorias ou um musicalizador, remover ou mover elementos,
  marcar uma hora fixa, mover, adicionar, remover ou restaurar um bloco
  (`POST /api/v1/automation/log/<date>/edits`). Como no ecrã, a linha no ar
  e as anteriores não podem mudar.

Remover o que está no ar é recusado, como no ecrã. Os ficheiros que ainda
não estão carregados não podem ser adicionados remotamente: vivem neste
computador, por isso adicione-os primeiro aqui.

Um botão que está a cinzento no ecrã também é recusado remotamente.

Um leitor cuja saída Main é [bit-perfect](bit-perfect.md#what-it-costs)
continua a funcionar remotamente, com os mesmos limites que no ecrã: `play` e
`previous` mudam de imediato, sem crossfade, e o seu volume fica fixo em
100 %. Um volume abaixo de 100 % é recusado (`409`, com o motivo), e
exatamente 100 % é aceite. Cada leitor diz se o seu volume está fixo
(`fader_locked`).

Um volume enviado como posição do fader (o `fader` da API, o `/volume` do
OSC) é uma posição na escala própria do fader no ecrã, de 0 (silêncio) a 1
(0 dB): 0,9 são cerca de −2,5 dB, 0,8 cerca de −5,3 dB e 0,5 cerca de
−16 dB. As versões anteriores usavam outra escala (0,8 era −12 dB, 0,5 era
−30 dB), por isso um script escrito para elas define agora níveis mais
altos: verifique os seus valores.

Cada faixa traz a sua medição de loudness (`loudness`, `null` até ser
medida) e a sua definição (`loudness_edit`: `excluded` e `trim_db`). Um
leitor a tocar ou em pausa, e cada cartucho a tocar, diz com que ganho de
[normalização](loudness.md) a sua faixa começou e porquê (`normalization`:
`gain_db` e um `status` como `applied`, `not_measured` ou `bit_perfect`).
`PUT /api/v1/tracks/<id>/loudness` com
`{"excluded": false, "trim_db": -1.5}` altera a definição, como a janela
**Loudness…**; um ajuste além do ajuste máximo é recusado (`409`, com o
motivo). As próprias definições da normalização (ativada ou desativada, o
objetivo, os limites) só se alteram neste computador. O OSC e o MIDI não têm
controlos de loudness.

A referência completa está na
[documentação técnica](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md).

Experimente num terminal:

    curl -s http://127.0.0.1:7380/api/v1/players
    curl -s -X POST http://127.0.0.1:7380/api/v1/players/<id>/play
    curl -s http://127.0.0.1:7380/api/v1/automation

Nada remoto pode pôr nada no ar sozinho depois de um arranque: a
automatização espera que alguém prima Reproduzir, no ecrã ou através da
API.

## Atualizações em direto {#live-updates}

Um cliente pode acompanhar as alterações à medida que acontecem em vez de
perguntar uma e outra vez. `GET /api/v1/events` é um fluxo de eventos: primeiro
o estado completo, depois cada alteração de leitor, lista, faixa ou
cartucheira, e os tempos do que está a tocar algumas vezes por segundo. A
automatização acrescenta três: `automation` (o seu estado mudou), `log` (as
linhas da Grelha mudaram, também só pelo relógio: volte a ler a Grelha) e
`as_run` (mais um elemento foi para o ar ou perdeu-se).

    curl -sN http://127.0.0.1:7380/api/v1/events

Uma página web usa `EventSource`. Os navegadores não podem enviar aí o token
como cabeçalho, por isso vai no endereço:
`/api/v1/events?token=<token>`.

## OSC {#osc}

O OSC é o protocolo habitual das superfícies de controlo, das mesas de luzes
e do software de controlo de espetáculos. Ative-o com `remote.osc.enabled`.
Fica à escuta na porta UDP 7381 deste computador. Para aceitar pacotes de
outros computadores, defina `remote.osc.bind` como `0.0.0.0` e liste os seus
endereços ou sub-redes em `remote.osc.allowed_sources` (por exemplo,
`"192.168.1.0/24"`). O OSC não tem palavra-passe, por isso mantenha-o numa
rede de estúdio de confiança.

Os leitores são numerados 1, 2, 3… como aparecem no ecrã. As colunas
**Grelha** e **Musicalizador** (ver [Automatização](automation.md)) não têm
número: são `/fauste/log/…` e `/fauste/music/…`, com as mesmas ações
(`/fauste/log/play` põe a automatização a funcionar) e `stop-after-current`
(1 ativado, 0 desativado). Os subscritores recebem também
`/fauste/log/running` e as horas de início do elemento seguinte e do bloco
seguinte. Os cartuchos são numerados na página visível.

    oscsend localhost 7381 /fauste/player/1/play
    oscsend localhost 7381 /fauste/player/2/volume f 0.8
    oscsend localhost 7381 /fauste/cart/3/fire

Uma superfície que queira mostrar o estado (luzes, nomes, contagens
decrescentes) subscreve, e depois recebe cada valor uma vez e a seguir só o
que muda. Quando um leitor ou um botão de cartucho desaparece (menos
leitores, uma página mais pequena), os seus endereços recebem uma vez um
valor vazio, para que a superfície os limpe. Tem de subscrever de novo num
minuto (`subscription_ttl_secs`) para continuar a receber:

    oscdump 9000 &
    oscsend localhost 7381 /fauste/subscribe i 9000

Num leitor cuja saída Main é bit-perfect, as mensagens `/volume` são
recusadas (o registo di-lo) e o leitor envia `/volume-locked` 1 aos
subscritores (0 caso contrário).

Um subscritor pode indicar qualquer porta do seu próprio endereço, e são
mantidos até `max_subscribers`. Quem pode enviar pode, portanto, também
subscrever. Esta é mais uma razão para manter o OSC numa rede de confiança.

O `oscsend` e o `oscdump` vêm com a liblo (`liblo-tools` no Debian e no
Ubuntu). A lista completa de endereços está na
[documentação técnica](https://github.com/sanchezfauste/fauste-player/blob/master/docs/technical/remote-api.md#osc).

## Todas as definições {#all-settings}

| Definição | Predefinição | Significado |
|---|---|---|
| `remote.http.enabled` | `false` | Ativar a API |
| `remote.http.bind` | `127.0.0.1` | Endereço onde escutar (um endereço IP) |
| `remote.http.port` | `7380` | Porta (1024–65535) |
| `remote.http.token` | vazio | Obrigatório fora deste computador; pelo menos 16 caracteres |
| `remote.http.cors_origins` | nenhuma | Origens web autorizadas a chamar a API |
| `remote.http.request_timeout_ms` | `10000` | O máximo que um pedido pode demorar |
| `remote.http.max_body_bytes` | `65536` | O maior corpo de pedido |
| `remote.http.max_event_clients` | `16` | Fluxos de eventos em direto em simultâneo |
| `remote.osc.enabled` | `false` | Ativar o OSC |
| `remote.osc.bind` | `127.0.0.1` | Endereço onde escutar |
| `remote.osc.port` | `7381` | Porta UDP (1024–65535) |
| `remote.osc.allowed_sources` | este computador | Endereços ou sub-redes cujos pacotes são aceites |
| `remote.osc.max_subscribers` | `16` | Subscritores em simultâneo |
| `remote.osc.subscription_ttl_secs` | `60` | Uma subscrição não renovada neste tempo termina |
| `remote.events.position_interval_ms` | `250` | Com que frequência os tempos são publicados durante a reprodução |

Os valores fora do intervalo são corrigidos quando o ficheiro é carregado, e
a correção fica registada.
