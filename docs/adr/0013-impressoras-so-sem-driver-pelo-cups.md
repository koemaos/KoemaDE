# 0013: Impressoras só as que dispensam driver, pelo CUPS

Data: 2026-12-11
Status: aceita

## Contexto

O KoemaOS precisava imprimir sem o usuário instalar nada à mão. Impressoras de rede e USB modernas falam IPP e dispensam driver; as outras exigem o driver do fabricante.

## Decisão

- Funcionam as impressoras sem driver: IPP Everywhere e AirPrint pela rede, e IPP sobre USB. As que exigem o driver do fabricante e o scanner ficam de fora.
- O sistema usa o CUPS (com o `avahi` e o `nss-mdns` para achar as impressoras da rede); imprimir é pela janela de impressão dos próprios aplicativos.
- A página **Impressoras** do Painel e o aviso de trabalho concluído do Koema Shell falam com o CUPS por IPP no socket local, sem depender da interface web do CUPS. O cliente IPP é escrito à mão, sem dependência nova.
- Escolher a impressora padrão do usuário (`~/.cups/lpoptions`) e cancelar o próprio trabalho não pedem senha. Adicionar e remover são do administrador: quem é do grupo `wheel` faz direto, e quem não é recebe o pedido de senha pela janela de senha do polkit do Koema Shell, por meio do `cups-pk-helper`.

## Alternativas descartadas

- **Suportar drivers de fabricante e scanner.** Exigiria empacotar drivers e arquivos PPD de terceiros; fica fora do que o sistema promete.
- **A página pedir e enviar as credenciais HTTP ao CUPS.** A página não deve guardar nem tratar senha: a do administrador é pedida pelo polkit.
- **Uma biblioteca IPP de terceiros.** O IPP é um formato binário simples; o codificador e o decodificador cabem em poucas centenas de linhas e não mudam as dependências.

## Consequências

- Uma impressora que só funciona com driver do fabricante não aparece como suportada, e a documentação diz isso.
- A fila que o `cups-browsed` mantém para uma impressora achada na rede não tem Remover, porque ele a refaz.
- O sistema liga `cups.socket`, `avahi-daemon.service` e `cups-browsed.service`.
