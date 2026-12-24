<p align="center">
  <img src="docs/images/claudius.jpg" alt="Claudius" width="100%">
</p>

<h3 align="center">Um império. Cada cidade tem um governador.</h3>

<p align="center">
  Um mundo online persistente para <em>Caesar III</em>: sua cidade continua num império dividido com outros jogadores,<br>
  onde vocês comerciam, fazem alianças, marcham e constroem juntos.
</p>

<p align="center">
  <a href="#baixar">Baixar</a> ·
  <a href="#o-que-se-faz-nele">O jogo</a> ·
  <a href="#tenha-seu-próprio-império">Ter um servidor</a> ·
  <a href="#compilar">Compilar</a> ·
  <a href="README.md">English</a>
</p>

---

## Baixar

| Sistema | Pacote |
| --- | --- |
| **Windows** 10 ou mais novo, 64 bits | [claudius-windows-x64.zip](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-windows-x64.zip) |
| **macOS**, Intel ou Apple silicon | [claudius-macos.dmg](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-macos.dmg) |
| **Linux** 64 bits | [claudius-linux-x64.AppImage](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-linux-x64.AppImage) |

**Você precisa da sua cópia do Caesar III** ([GOG](https://www.gog.com/game/caesar_3), [Steam](https://store.steampowered.com/app/517790/Caesar_3/)
ou o CD antigo). O Claudius não traz nenhum arquivo dele.

1. Abra o Claudius e escolha a pasta onde está o Caesar III.
2. No menu, entre em **Império online**, escreva o endereço de um servidor e o seu nome de governador.
3. Escolha um lugar no mapa e funde sua cidade.

Não há senha: seu computador guarda uma chave que é sua. Daí em diante o próprio jogo oferece cada versão nova.
Mais em [Running Claudius](doc/RUNNING.md) (em inglês).

## O que se faz nele

<table>
  <tr>
    <td width="50%"><img src="docs/images/empire.jpg" alt="Mapa do império com cidades, navios e exércitos a caminho"></td>
    <td width="50%"><img src="docs/images/market.jpg" alt="O mercado, com ofertas de outros governadores"></td>
  </tr>
  <tr>
    <td><strong>Um império que continua.</strong> Mercadorias e exércitos levam tempo real para cruzar o mapa. Quando você volta, o jogo conta o que aconteceu.</td>
    <td><strong>Um mercado feito por jogadores.</strong> Nenhuma terra produz tudo. Dê ordens à mão, ou regras para a cidade comprar e vender sozinha.</td>
  </tr>
  <tr>
    <td><img src="docs/images/siege.jpg" alt="Legiões defendendo uma cidade num cerco"></td>
    <td><img src="docs/images/rankings.jpg" alt="Classificação dos governadores na temporada"></td>
  </tr>
  <tr>
    <td><strong>Cercos nas ruas.</strong> A batalha é na cidade de verdade, os dois lados comandam, e os oficiais defendem se você não está. Você escolhe as horas em que um cerco pode começar, e nenhuma cidade é apagada.</td>
    <td><strong>Motivos para voltar.</strong> Pedidos de Roma, temporadas com títulos e uma grande obra que é maior do que uma cidade só consegue.</td>
  </tr>
</table>

E ainda: bloqueios e escoltas no mar, tributos, alianças que mandam legiões umas às outras, pactos, mensagens e presentes, e cidades
governadas por Roma para que ninguém jogue sozinho. O império online está em português, inglês e espanhol.

O jogo para uma pessoa continua lá: missões, campanhas personalizadas e o editor de mapas.

## Tenha seu próprio império

Um servidor é um programa e um banco PostgreSQL. Com Docker:

```sh
git clone https://github.com/dathannobrega/claudius && cd claudius
echo "CLAUDIUS_DB_PASSWORD=$(openssl rand -hex 24)" > online/deploy/.env
docker compose -f online/deploy/compose.yaml up -d --build
docker compose -f online/deploy/compose.yaml logs world
```

Abra a porta **29073, em UDP e TCP**. O log mostra a impressão digital do servidor, que cada jogador confirma na primeira vez.
O servidor não precisa dos arquivos do Caesar III.

Para Debian há um pacote, `claudius-server-debian-x64.tar.gz`, com um [instalador](online/deploy/debian/install.sh) que também atualiza
e copia o banco antes. As regras do seu império estão em [`world.toml`](online/config/world.toml).

## Compilar

O jogo é em C com SDL; o servidor e a rede, em Rust. É preciso CMake, SDL2, SDL2_mixer e Rust 1.90 ou mais novo:

```sh
git clone --recursive https://github.com/dathannobrega/claudius && cd claudius
cmake -S . -B build && cmake --build build -j
```

A documentação técnica está em inglês: comece por [ARCHITECTURE.md](docs/online/ARCHITECTURE.md). Para contribuir, leia
[CONTRIBUTING.md](CONTRIBUTING.md). Relatos de problemas podem ser em português.

## De onde vem

O Claudius é um projeto próprio, apoiado no trabalho de outras pessoas. O motor vem do
[Augustus](https://github.com/Keriew/augustus), de Keriew, José Cadete e muitos colaboradores, que por sua vez vem do
[Julius](https://github.com/bvschaik/julius), de Bianca van Schaik. O histórico deste repositório guarda cada commit deles. O império
online, o servidor e a rede foram acrescentados aqui a partir de 2026. Nenhum dos dois projetos responde pelo Claudius: traga os
problemas dele para cá, não para lá.

## Licença

O código está sob a [GNU AGPL 3.0](LICENSE.txt): quem mantém um servidor modificado para outras pessoas tem de oferecer a elas o
código-fonte. As imagens e os sons de `res/assets` estão sob [CC BY-SA 3.0](res/assets/LICENSE).

Caesar III é marca dos seus donos. O Claudius não é feito, patrocinado nem aprovado por eles, e não inclui os arquivos deles.
