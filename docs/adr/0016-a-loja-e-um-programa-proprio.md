# 0016: A Loja é um programa próprio, em GTK e Rust, sem ajudante de administrador

Data: 2026-12-16
Status: aceita

## Contexto

O dono pediu uma loja de aplicativos a partir do instalador do CachyOS (GPL-3, em C++ e Qt), com ideias do Bazaar. O instalador já cobre repositórios, AUR, Flatpak e AppImage, mas usa Qt, que a imagem não tem (uns 270 MB), não aceita os Temas nem as peças do KoemaDE, e instala os pacotes por um ajudante próprio que roda como administrador. Ele também executa o AppImage para ler o nome e o ícone.

## Decisão

- A Loja é um programa novo, em GTK 4 e Rust, com as peças e a paleta do Painel de Configurações. O que se traz do instalador do CachyOS é a lógica, com o crédito e o aviso de direitos no arquivo. Do Bazaar vêm só ideias, nenhum código.
- Nenhum ajudante de administrador próprio. Repositórios e pacotes montados do AUR são instalados pelo PackageKit, que já está na imagem, sempre com "só pacotes confiáveis" e com simulação antes.
- A Loja não atualiza nada. As atualizações de todas as Fontes são da página Atualizações do Painel de Configurações.
- O que os dois programas sabem sobre AppImages está numa biblioteca só, `koema-appimage`. Um AppImage nunca é executado para ser lido: um programa pequeno o lê dentro do `bubblewrap`, sem rede e sem a pasta pessoal.

## Alternativas

- **Fork de verdade, em Qt:** chegava antes, mas traria outro conjunto de bibliotecas e uma aparência imitada. O dono recusou.
- **Falar com o `alpm` direto:** daria mais controle, mas exige um processo administrador escrito por nós, que é a parte mais perigosa de uma loja.
- **Adotar o Bazaar ou o GNOME Software:** nenhum dos dois cobre as quatro Fontes, e ambos usam a libadwaita.

## Consequências

- As correções feitas no instalador do CachyOS não chegam sozinhas; são trazidas à mão.
- O PackageKit no Arch instala também todas as atualizações pendentes quando instala um pacote. Por isso a Loja simula antes e, se houver atualizações, manda a pessoa ao Painel e continua depois.
- O AUR não passa pelo PackageKit até a hora de instalar: a busca, a revisão da receita e a montagem isolada são nossas.
