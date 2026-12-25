# Words of the online game in English, Spanish and Portuguese

One word for one thing, in every text that a player reads. Whoever adds a text writes it in the three languages with the words of this table. `test/translation/check.sh` says what is missing.

| English | Español | Português | What it is |
| --- | --- | --- | --- |
| online empire | imperio en línea | império online | The realm of a server, with all its cities |
| governor | gobernador | governador | A player |
| place | lugar | lugar | Where a city stands or can be founded |
| city governed by Rome | ciudad gobernada por Roma | cidade governada por Roma | A city without a player |
| treasury | tesoro | tesouro | The denarii of a city |
| goods | mercancía, mercancías | mercadoria, mercadorias | Anything that is stored and traded |
| load | carga | carga | The unit in which goods are counted |
| warehouse | almacén | armazém | |
| granary | granero | celeiro | |
| market | mercado | mercado | Where governors trade; also the building |
| offer | oferta | oferta | What somebody else buys or sells |
| order | orden | ordem | What the player buys or sells, and what they command |
| rule | regla | regra | What a city buys or sells by itself, every month |
| shipment | transporte | transporte | Goods on their way |
| outside the walls | fuera de las murallas | fora das muralhas | Where goods wait that do not fit in the city |
| news | noticias | notícias | What changes the price of a good for some hours |
| gift | regalo | presente | Goods sent without a price |
| notice of the empire | aviso del imperio | aviso do império | A window that the server describes. In the code, a panel |
| money held | dinero retenido | dinheiro retido | Denarii set apart for the orders to buy |
| siege | asedio | cerco | The battle for a city |
| siege hours | horas de asedio | horas de cerco | When a siege of the city may begin |
| shield, protection | protección de Roma | proteção de Roma | While nobody can attack the city |
| truce | tregua | trégua | The time before the fight, and a port that nobody can close again yet |
| legion | legión | legião | |
| fort | fuerte | forte | |
| barracks | barraca | quartel | |
| defence orders | plan defensivo | plano de defesa | What the officers do in a siege without the player |
| garrison | guarnición | guarnição | The legions that defend a city |
| officers | oficiales | oficiais | Who commands when the player is not there |
| morale | moral (la) | moral (o) | |
| equipment | equipo | equipamento | What the legions consume |
| wall | muralla | muralha | |
| gate | puerta | portão | |
| breach | brecha | brecha | A hole in a wall |
| center | centro | centro | What the attackers have to hold |
| loot | botín | saque | What the winner takes at once |
| revenge | venganza | vingança | The siege of a city that the server governs against whoever beat it |
| prize | premio | prêmio | What a city gets that resists a revenge |
| tribute | tributo | tributo | The part of the production that the loser gives for some years |
| march | marcha | marcha | An army or a fleet on its way |
| turn back | dar media vuelta | dar meia-volta | |
| fleet | flota | frota | Legions in ships |
| port | puerto | porto | |
| dock | muelle | cais | The building |
| blockade | bloqueo | bloqueio | A port closed by a fleet |
| escort | escolta | escolta | A fleet that guards a port |
| peace, pact | paz | paz | The agreement of two governors |
| alliance | alianza | aliança | |
| ally | aliado | aliado | |
| reinforcement, help | refuerzo | reforço | Legions that defend the city of an ally |
| camp | campamento | acampamento | Where they stay in that city |
| proposal | propuesta | proposta | An offer of peace, or an invitation |
| to silence | silenciar | silenciar | Neither messages nor goods between two governors |
| request of Rome | petición de Roma | pedido de Roma | A goal |
| agreement with Rome | acuerdo con Roma | acordo com Roma | Rome takes over the debt of a city, that pays it with its profits. Not the peace of two governors |
| tax collector | recaudador | coletor | He walks from a forum or a senate |
| season | temporada | temporada | Of the rankings |
| ranking | clasificación | classificação | |
| glory | gloria | glória | The points of the requests |
| great work | gran obra | grande obra | The lighthouse or the road that all the cities build together in a season |
| stage | etapa | etapa | A part of the great work, with its own goods |
| builder | constructor | construtor | Who gave enough to a stage |
| to give | dar | dar | Goods or denarii, to the great work. They do not come back |
| lighthouse | faro | farol | |
| version of the game | versión del juego | versão do jogo | What the player updates |
| advisor | asesor | conselheiro | |
| entertainment | entretenimiento | entretenimento | |
| great monument | gran monumento | grande monumento | |
| road | carretera | estrada | |
| rock | roca | rocha | |
| quarry | cantera | pedreira | |

The goods and the legions have their own keys (`TR_ONLINE_RESOURCE_*`, `TR_ONLINE_LEGION_NAME_*`), because the original game has them only in its own language.

## How to write them

- Spanish is neutral, for Spain and America: "tú" to the player and "ustedes" to two of them. Portuguese is that of Brazil: "você".
- What the player does is an infinitive on a button ("Enviar", "Vender") and an imperative in a sentence ("Elige", "Escolha").
- `%1`, `%2` and `%3` are the same in the three languages, in the order that each one needs.
- `{1:load|loads}` is "load" if `%1` is 1 and "loads" if it is not. Only `online_text()` understands it. Nothing is written "load(s)".
- A number is given to the text by `online_text_number()`: 23,580 in English, and 23.580 in Spanish and Portuguese.
- The fonts of the original game have the accents, ñ, ¿ and ¡, but not `…`, `–`, `—`, curly quotes, `«»`, `#`, `&`, `<`, `>`, `@` or `|`.
- A button has the room of the English word. The scripts of `test/online` print every text that is drawn cut ("cut text in market, 9 pixels
  too long: …"): the names of cities and governors may be cut, words of the game may not.
