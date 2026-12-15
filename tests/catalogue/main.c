/*
 * tests/catalogue/main.c — Paillasse du catalogue initial (phase 3, étape 12).
 *
 * Les dix composants de la section 8.4 tournent ensemble, écrits comme un
 * projet STM32CubeMX (même code HAL que sur la vraie carte) ; câblage dans
 * prebench.toml. Une boucle de 20 ms :
 *   - potentiomètre (ADC1_IN0) -> servomoteur (TIM4_CH1, 1000 à 2000 µs) et
 *     hauteur du buzzer passif (TIM2_CH3, 400 à 2000 Hz) ;
 *   - bouton (PA4, pull-up interne, actif bas) : mode suivant (1 à 7), bip de
 *     150 ms ; le mode donne la couleur de la LED RGB (bit 0 rouge, bit 1 vert,
 *     bit 2 bleu ; TIM3 CH1 à CH3 à 1 kHz, intensité = curseur du joker) et
 *     celle du ruban ;
 *   - LED rouge (PA1) : battement de cœur, bascule toutes les 500 ms ;
 *   - toutes les 100 ms : MPU6050 (accélérations), registre 0x20 du joker I2C
 *     (curseur), OLED (texte), TFT (bulle de niveau qui suit l'inclinaison :
 *     seules l'ancienne et la nouvelle position sont réécrites ; SPI3 sur
 *     D3/D5/D4), ligne du traceur sur USART2 ;
 *   - toutes les 60 ms : ruban WS2812 (TIM1_CH1 et DMA), point à traînée de
 *     la couleur du mode.
 * Au démarrage, USART2 annonce les identifiants lus : « mpu:0x68 »,
 * « joker:42 » (registre 0x00), « tft:0x9341 ».
 */
#include <stdio.h>
#include <string.h>

#include "stm32f4xx_hal.h"

/* --- Broches ----------------------------------------------------------------------------- */

#define LED_PORT GPIOA
#define LED_PIN  GPIO_PIN_1
#define BTN_PORT GPIOA
#define BTN_PIN  GPIO_PIN_4
#define CS_PORT  GPIOA
#define CS_PIN   GPIO_PIN_9
#define DC_PORT  GPIOC
#define DC_PIN   GPIO_PIN_7
#define RST_PORT GPIOA
#define RST_PIN  GPIO_PIN_10

#define OLED_ADDR  (0x3Cu << 1)
#define MPU_ADDR   (0x68u << 1)
#define JOKER_ADDR (0x50u << 1)

/* --- Ruban WS2812 : 800 kHz (84 MHz / 105), 1 = 67, 0 = 34, 50 créneaux de repos --------- */

#define LEDS        8u
#define T1H         67u
#define T0H         34u
#define RESET_SLOTS 50u

/* --- TFT ---------------------------------------------------------------------------------- */

#define TFT_W  240u
#define TFT_H  320u
#define BUBBLE 16u
#define BLACK  0x0000u
#define WHITE  0xFFFFu

UART_HandleTypeDef huart2;
ADC_HandleTypeDef hadc1;
I2C_HandleTypeDef hi2c1;
SPI_HandleTypeDef hspi3;
TIM_HandleTypeDef htim1;
TIM_HandleTypeDef htim2;
TIM_HandleTypeDef htim3;
TIM_HandleTypeDef htim4;
DMA_HandleTypeDef hdma_tim1_ch1;

/* Déclarée dans le main.h d'un projet CubeMX. */
void HAL_TIM_MspPostInit(TIM_HandleTypeDef *htim);

static uint16_t strip_pwm[LEDS * 24u + RESET_SLOTS];
static uint8_t strip_grb[LEDS][3];
static volatile int strip_sent;
static uint8_t oled[128 * 8];
/* Bande de 20 lignes de 240 pixels au plus, octets dans l'ordre du fil. */
static uint8_t band[TFT_W * 20u * 2u];

#define PRINT(...)                                                                  \
    do {                                                                            \
        char line_[96];                                                             \
        int len_ = snprintf(line_, sizeof line_, __VA_ARGS__);                      \
        HAL_UART_Transmit(&huart2, (const uint8_t *)line_, (uint16_t)len_, 100);    \
    } while (0)

/* --- OLED SSD1306 ------------------------------------------------------------------------ */

/* Police 5 × 7 (colonnes, bit 0 en haut), caractères utilisés seulement. */
static const struct {
    char ch;
    uint8_t cols[5];
} FONT[] = {
    { ' ', { 0x00, 0x00, 0x00, 0x00, 0x00 } }, { '-', { 0x08, 0x08, 0x08, 0x08, 0x08 } },
    { '0', { 0x3E, 0x51, 0x49, 0x45, 0x3E } }, { '1', { 0x00, 0x42, 0x7F, 0x40, 0x00 } },
    { '2', { 0x42, 0x61, 0x51, 0x49, 0x46 } }, { '3', { 0x21, 0x41, 0x45, 0x4B, 0x31 } },
    { '4', { 0x18, 0x14, 0x12, 0x7F, 0x10 } }, { '5', { 0x27, 0x45, 0x45, 0x45, 0x39 } },
    { '6', { 0x3C, 0x4A, 0x49, 0x49, 0x30 } }, { '7', { 0x01, 0x71, 0x09, 0x05, 0x03 } },
    { '8', { 0x36, 0x49, 0x49, 0x49, 0x36 } }, { '9', { 0x06, 0x49, 0x49, 0x29, 0x1E } },
    { 'P', { 0x7F, 0x09, 0x09, 0x09, 0x06 } }, { 'a', { 0x20, 0x54, 0x54, 0x54, 0x78 } },
    { 'b', { 0x7F, 0x48, 0x44, 0x44, 0x38 } }, { 'c', { 0x38, 0x44, 0x44, 0x44, 0x20 } },
    { 'd', { 0x38, 0x44, 0x44, 0x48, 0x7F } }, { 'e', { 0x38, 0x54, 0x54, 0x54, 0x18 } },
    { 'h', { 0x7F, 0x08, 0x04, 0x04, 0x78 } }, { 'j', { 0x20, 0x40, 0x44, 0x3D, 0x00 } },
    { 'k', { 0x7F, 0x10, 0x28, 0x44, 0x00 } }, { 'm', { 0x7C, 0x04, 0x18, 0x04, 0x78 } },
    { 'n', { 0x7C, 0x08, 0x04, 0x04, 0x78 } }, { 'o', { 0x38, 0x44, 0x44, 0x44, 0x38 } },
    { 'p', { 0x7C, 0x14, 0x14, 0x14, 0x08 } }, { 'r', { 0x7C, 0x08, 0x04, 0x04, 0x08 } },
    { 't', { 0x04, 0x3F, 0x44, 0x40, 0x20 } }, { 'x', { 0x44, 0x28, 0x10, 0x28, 0x44 } },
    { 'y', { 0x0C, 0x50, 0x50, 0x50, 0x3C } },
};

static void oled_cmds(const uint8_t *cmds, uint16_t n)
{
    HAL_I2C_Mem_Write(&hi2c1, OLED_ADDR, 0x00, I2C_MEMADD_SIZE_8BIT, (uint8_t *)cmds, n, 100);
}

static void oled_init(void)
{
    static const uint8_t init[] = {
        0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00,
        0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF,
    };
    oled_cmds(init, sizeof init);
}

static void oled_text(unsigned x, unsigned page, const char *s)
{
    for (; *s != '\0' && x + 5u <= 128u; ++s, x += 6u) {
        for (size_t i = 0; i < sizeof FONT / sizeof FONT[0]; ++i) {
            if (FONT[i].ch == *s) {
                memcpy(&oled[page * 128u + x], FONT[i].cols, 5);
                break;
            }
        }
    }
}

static void oled_show(void)
{
    static const uint8_t window[] = { 0x21, 0, 127, 0x22, 0, 7 };
    oled_cmds(window, sizeof window);
    HAL_I2C_Mem_Write(&hi2c1, OLED_ADDR, 0x40, I2C_MEMADD_SIZE_8BIT, oled, sizeof oled, 100);
}

/* --- TFT ILI9341 ------------------------------------------------------------------------- */

static void tft_command(uint8_t c)
{
    HAL_GPIO_WritePin(DC_PORT, DC_PIN, GPIO_PIN_RESET);
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_RESET);
    HAL_SPI_Transmit(&hspi3, &c, 1, 10);
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_SET);
}

static void tft_data(const uint8_t *data, uint16_t len)
{
    HAL_GPIO_WritePin(DC_PORT, DC_PIN, GPIO_PIN_SET);
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_RESET);
    HAL_SPI_Transmit(&hspi3, data, len, 100);
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_SET);
}

static void tft_command_args(uint8_t c, const uint8_t *args, uint16_t n)
{
    tft_command(c);
    tft_data(args, n);
}

/* Rectangle uni, par bandes de 20 lignes. */
static void tft_fill(uint16_t x, uint16_t y, uint16_t w, uint16_t h, uint16_t color)
{
    uint16_t x1 = (uint16_t)(x + w - 1u), y1 = (uint16_t)(y + h - 1u);
    uint8_t col[4] = { (uint8_t)(x >> 8), (uint8_t)x, (uint8_t)(x1 >> 8), (uint8_t)x1 };
    uint8_t row[4] = { (uint8_t)(y >> 8), (uint8_t)y, (uint8_t)(y1 >> 8), (uint8_t)y1 };
    tft_command_args(0x2A, col, 4); /* CASET */
    tft_command_args(0x2B, row, 4); /* PASET */
    tft_command(0x2C);              /* RAMWR */
    uint32_t lines = h < 20u ? h : 20u;
    for (uint32_t i = 0; i < (uint32_t)w * lines; ++i) {
        band[2 * i] = (uint8_t)(color >> 8);
        band[2 * i + 1] = (uint8_t)color;
    }
    for (uint32_t done = 0; done < h; done += lines) {
        uint32_t n = h - done < lines ? h - done : lines;
        tft_data(band, (uint16_t)(w * n * 2u));
    }
}

static uint16_t tft_read_id(void)
{
    uint8_t c = 0xD3, rx[4] = { 0 }, tx[4] = { 0 };
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_RESET);
    HAL_GPIO_WritePin(DC_PORT, DC_PIN, GPIO_PIN_RESET);
    HAL_SPI_Transmit(&hspi3, &c, 1, 10);
    HAL_GPIO_WritePin(DC_PORT, DC_PIN, GPIO_PIN_SET);
    HAL_SPI_TransmitReceive(&hspi3, tx, rx, 4, 10);
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_SET);
    return (uint16_t)((rx[2] << 8) | rx[3]);
}

static void tft_init(void)
{
    HAL_GPIO_WritePin(RST_PORT, RST_PIN, GPIO_PIN_RESET);
    HAL_Delay(5);
    HAL_GPIO_WritePin(RST_PORT, RST_PIN, GPIO_PIN_SET);
    HAL_Delay(120);
    tft_command(0x01); /* SWRESET */
    HAL_Delay(150);
    tft_command_args(0x3A, (const uint8_t[]){ 0x55 }, 1); /* COLMOD : 16 bits */
    tft_command_args(0x36, (const uint8_t[]){ 0x48 }, 1); /* MADCTL : portrait, BGR */
    tft_command(0x11);                                    /* SLPOUT */
    HAL_Delay(120);
    tft_command(0x29); /* DISPON */
}

/* Couleur RGB565 du mode (bit 0 rouge, bit 1 vert, bit 2 bleu). */
static uint16_t mode_rgb565(unsigned mode)
{
    return (uint16_t)(((mode & 1u) ? 0xF800u : 0u) | ((mode & 2u) ? 0x07E0u : 0u) | ((mode & 4u) ? 0x001Fu : 0u));
}

/* Fond du niveau : bandeau du haut à la couleur du mode, reste noir. */
static void tft_background(unsigned mode)
{
    tft_fill(0, 0, TFT_W, 40, mode_rgb565(mode));
    tft_fill(0, 40, TFT_W, TFT_H - 40u, BLACK);
}

/* --- Ruban WS2812 ------------------------------------------------------------------------ */

static void strip_show(void)
{
    unsigned k = 0;
    for (unsigned i = 0; i < LEDS; ++i) {
        for (unsigned c = 0; c < 3; ++c) {
            for (int bit = 7; bit >= 0; --bit) {
                strip_pwm[k++] = ((strip_grb[i][c] >> bit) & 1u) ? T1H : T0H;
            }
        }
    }
    while (k < sizeof strip_pwm / sizeof strip_pwm[0]) {
        strip_pwm[k++] = 0;
    }
    strip_sent = 0;
    HAL_TIM_PWM_Start_DMA(&htim1, TIM_CHANNEL_1, (uint32_t *)strip_pwm,
                          (uint16_t)(sizeof strip_pwm / sizeof strip_pwm[0]));
    while (!strip_sent) {
        HAL_Delay(1);
    }
}

void HAL_TIM_PWM_PulseFinishedCallback(TIM_HandleTypeDef *htim)
{
    if (htim == &htim1) {
        HAL_TIM_PWM_Stop_DMA(&htim1, TIM_CHANNEL_1);
        strip_sent = 1;
    }
}

/* Point de la couleur du mode qui court, avec une traînée dégradée. */
static void strip_step(unsigned step, unsigned mode)
{
    for (unsigned i = 0; i < LEDS; ++i) {
        unsigned d = (step + LEDS - i) % LEDS;
        uint8_t v = d == 0 ? 64u : d == 1 ? 24u : d == 2 ? 8u : 0u;
        strip_grb[i][0] = (mode & 2u) ? v : 0u; /* G */
        strip_grb[i][1] = (mode & 1u) ? v : 0u; /* R */
        strip_grb[i][2] = (mode & 4u) ? v : 0u; /* B */
    }
    strip_show();
}

/* --- CubeMX : MSP ------------------------------------------------------------------------ */

void HAL_ADC_MspInit(ADC_HandleTypeDef *hadc)
{
    if (hadc->Instance == ADC1) {
        GPIO_InitTypeDef gpio = { 0 };
        __HAL_RCC_ADC1_CLK_ENABLE();
        __HAL_RCC_GPIOA_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_0;
        gpio.Mode = GPIO_MODE_ANALOG;
        gpio.Pull = GPIO_NOPULL;
        HAL_GPIO_Init(GPIOA, &gpio);
    }
}

void HAL_I2C_MspInit(I2C_HandleTypeDef *hi2c)
{
    if (hi2c->Instance == I2C1) {
        GPIO_InitTypeDef gpio = { 0 };
        __HAL_RCC_GPIOB_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_8 | GPIO_PIN_9;
        gpio.Mode = GPIO_MODE_AF_OD;
        gpio.Pull = GPIO_NOPULL;
        gpio.Speed = GPIO_SPEED_FREQ_VERY_HIGH;
        gpio.Alternate = GPIO_AF4_I2C1;
        HAL_GPIO_Init(GPIOB, &gpio);
        __HAL_RCC_I2C1_CLK_ENABLE();
    }
}

void HAL_SPI_MspInit(SPI_HandleTypeDef *hspi)
{
    if (hspi->Instance == SPI3) {
        GPIO_InitTypeDef gpio = { 0 };
        __HAL_RCC_SPI3_CLK_ENABLE();
        __HAL_RCC_GPIOB_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_3 | GPIO_PIN_4 | GPIO_PIN_5; /* SCK, MISO, MOSI */
        gpio.Mode = GPIO_MODE_AF_PP;
        gpio.Pull = GPIO_NOPULL;
        gpio.Speed = GPIO_SPEED_FREQ_VERY_HIGH;
        gpio.Alternate = GPIO_AF6_SPI3;
        HAL_GPIO_Init(GPIOB, &gpio);
    }
}

void HAL_TIM_PWM_MspInit(TIM_HandleTypeDef *htim)
{
    if (htim->Instance == TIM1) {
        __HAL_RCC_TIM1_CLK_ENABLE();
        __HAL_RCC_DMA2_CLK_ENABLE();
        hdma_tim1_ch1.Instance = DMA2_Stream1;
        hdma_tim1_ch1.Init.Channel = DMA_CHANNEL_6;
        hdma_tim1_ch1.Init.Direction = DMA_MEMORY_TO_PERIPH;
        hdma_tim1_ch1.Init.PeriphInc = DMA_PINC_DISABLE;
        hdma_tim1_ch1.Init.MemInc = DMA_MINC_ENABLE;
        hdma_tim1_ch1.Init.PeriphDataAlignment = DMA_PDATAALIGN_HALFWORD;
        hdma_tim1_ch1.Init.MemDataAlignment = DMA_MDATAALIGN_HALFWORD;
        hdma_tim1_ch1.Init.Mode = DMA_NORMAL;
        hdma_tim1_ch1.Init.Priority = DMA_PRIORITY_LOW;
        HAL_DMA_Init(&hdma_tim1_ch1);
        __HAL_LINKDMA(htim, hdma[TIM_DMA_ID_CC1], hdma_tim1_ch1);
        HAL_NVIC_SetPriority(DMA2_Stream1_IRQn, 0, 0);
        HAL_NVIC_EnableIRQ(DMA2_Stream1_IRQn);
    } else if (htim->Instance == TIM2) {
        __HAL_RCC_TIM2_CLK_ENABLE();
    } else if (htim->Instance == TIM3) {
        __HAL_RCC_TIM3_CLK_ENABLE();
    } else if (htim->Instance == TIM4) {
        __HAL_RCC_TIM4_CLK_ENABLE();
    }
}

void HAL_TIM_MspPostInit(TIM_HandleTypeDef *htim)
{
    GPIO_InitTypeDef gpio = { 0 };
    gpio.Mode = GPIO_MODE_AF_PP;
    gpio.Pull = GPIO_NOPULL;
    gpio.Speed = GPIO_SPEED_FREQ_LOW;
    if (htim->Instance == TIM1) {
        __HAL_RCC_GPIOA_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_8; /* D7, ruban */
        gpio.Alternate = GPIO_AF1_TIM1;
        HAL_GPIO_Init(GPIOA, &gpio);
    } else if (htim->Instance == TIM2) {
        __HAL_RCC_GPIOB_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_10; /* D6, buzzer */
        gpio.Alternate = GPIO_AF1_TIM2;
        HAL_GPIO_Init(GPIOB, &gpio);
    } else if (htim->Instance == TIM3) {
        __HAL_RCC_GPIOA_CLK_ENABLE();
        __HAL_RCC_GPIOB_CLK_ENABLE();
        gpio.Alternate = GPIO_AF2_TIM3;
        gpio.Pin = GPIO_PIN_6 | GPIO_PIN_7; /* D12, D11 : rouge, vert */
        HAL_GPIO_Init(GPIOA, &gpio);
        gpio.Pin = GPIO_PIN_0; /* A3 : bleu */
        HAL_GPIO_Init(GPIOB, &gpio);
    } else if (htim->Instance == TIM4) {
        __HAL_RCC_GPIOB_CLK_ENABLE();
        gpio.Pin = GPIO_PIN_6; /* D10, servomoteur */
        gpio.Alternate = GPIO_AF2_TIM4;
        HAL_GPIO_Init(GPIOB, &gpio);
    }
}

/* --- CubeMX : initialisation ------------------------------------------------------------- */

static void SystemClock_Config(void)
{
    RCC_OscInitTypeDef osc = { 0 };
    RCC_ClkInitTypeDef clk = { 0 };
    osc.OscillatorType = RCC_OSCILLATORTYPE_HSI;
    osc.HSIState = RCC_HSI_ON;
    osc.PLL.PLLState = RCC_PLL_ON;
    osc.PLL.PLLSource = RCC_PLLSOURCE_HSI;
    osc.PLL.PLLM = 16;
    osc.PLL.PLLN = 336;
    osc.PLL.PLLP = RCC_PLLP_DIV4;
    osc.PLL.PLLQ = 7;
    HAL_RCC_OscConfig(&osc);
    clk.ClockType = RCC_CLOCKTYPE_HCLK | RCC_CLOCKTYPE_SYSCLK | RCC_CLOCKTYPE_PCLK1 | RCC_CLOCKTYPE_PCLK2;
    clk.SYSCLKSource = RCC_SYSCLKSOURCE_PLLCLK;
    clk.AHBCLKDivider = RCC_SYSCLK_DIV1;
    clk.APB1CLKDivider = RCC_HCLK_DIV2;
    clk.APB2CLKDivider = RCC_HCLK_DIV1;
    HAL_RCC_ClockConfig(&clk, FLASH_LATENCY_2);
}

static void MX_GPIO_Init(void)
{
    GPIO_InitTypeDef gpio = { 0 };
    __HAL_RCC_GPIOA_CLK_ENABLE();
    __HAL_RCC_GPIOB_CLK_ENABLE();
    __HAL_RCC_GPIOC_CLK_ENABLE();
    /* Niveaux de repos avant la configuration, comme CubeMX. */
    HAL_GPIO_WritePin(CS_PORT, CS_PIN, GPIO_PIN_SET);
    HAL_GPIO_WritePin(DC_PORT, DC_PIN, GPIO_PIN_SET);
    HAL_GPIO_WritePin(RST_PORT, RST_PIN, GPIO_PIN_SET);
    HAL_GPIO_WritePin(LED_PORT, LED_PIN, GPIO_PIN_RESET);
    gpio.Mode = GPIO_MODE_OUTPUT_PP;
    gpio.Pull = GPIO_NOPULL;
    gpio.Speed = GPIO_SPEED_FREQ_LOW;
    gpio.Pin = LED_PIN | CS_PIN | RST_PIN;
    HAL_GPIO_Init(GPIOA, &gpio);
    gpio.Pin = DC_PIN;
    HAL_GPIO_Init(GPIOC, &gpio);
    gpio.Mode = GPIO_MODE_INPUT;
    gpio.Pull = GPIO_PULLUP;
    gpio.Pin = BTN_PIN;
    HAL_GPIO_Init(BTN_PORT, &gpio);
}

static void MX_USART2_UART_Init(void)
{
    __HAL_RCC_USART2_CLK_ENABLE();
    huart2.Instance = USART2;
    huart2.Init.BaudRate = 115200;
    huart2.Init.WordLength = UART_WORDLENGTH_8B;
    huart2.Init.StopBits = UART_STOPBITS_1;
    huart2.Init.Parity = UART_PARITY_NONE;
    huart2.Init.Mode = UART_MODE_TX_RX;
    HAL_UART_Init(&huart2);
}

static void MX_ADC1_Init(void)
{
    hadc1.Instance = ADC1;
    hadc1.Init.ClockPrescaler = ADC_CLOCK_SYNC_PCLK_DIV4;
    hadc1.Init.Resolution = ADC_RESOLUTION_12B;
    hadc1.Init.ScanConvMode = DISABLE;
    hadc1.Init.ContinuousConvMode = DISABLE;
    hadc1.Init.ExternalTrigConv = ADC_SOFTWARE_START;
    hadc1.Init.DataAlign = ADC_DATAALIGN_RIGHT;
    hadc1.Init.NbrOfConversion = 1;
    hadc1.Init.EOCSelection = ADC_EOC_SINGLE_CONV;
    HAL_ADC_Init(&hadc1);
    ADC_ChannelConfTypeDef ch = { 0 };
    ch.Channel = ADC_CHANNEL_0;
    ch.Rank = 1;
    ch.SamplingTime = ADC_SAMPLETIME_84CYCLES;
    HAL_ADC_ConfigChannel(&hadc1, &ch);
}

static void MX_I2C1_Init(void)
{
    hi2c1.Instance = I2C1;
    hi2c1.Init.ClockSpeed = 400000;
    hi2c1.Init.AddressingMode = I2C_ADDRESSINGMODE_7BIT;
    HAL_I2C_Init(&hi2c1);
}

static void MX_SPI3_Init(void)
{
    hspi3.Instance = SPI3;
    hspi3.Init.Mode = SPI_MODE_MASTER;
    hspi3.Init.Direction = SPI_DIRECTION_2LINES;
    hspi3.Init.DataSize = SPI_DATASIZE_8BIT;
    hspi3.Init.CLKPolarity = SPI_POLARITY_LOW;
    hspi3.Init.CLKPhase = SPI_PHASE_1EDGE;
    hspi3.Init.NSS = SPI_NSS_SOFT;
    hspi3.Init.BaudRatePrescaler = SPI_BAUDRATEPRESCALER_2;
    hspi3.Init.FirstBit = SPI_FIRSTBIT_MSB;
    HAL_SPI_Init(&hspi3);
}

/* Timer en PWM : prescaler et période en tics ; canaux configurés ensuite. */
static void pwm_timer_init(TIM_HandleTypeDef *htim, TIM_TypeDef *inst, uint32_t prescaler, uint32_t period)
{
    htim->Instance = inst;
    htim->Init.Prescaler = prescaler;
    htim->Init.CounterMode = TIM_COUNTERMODE_UP;
    htim->Init.Period = period;
    htim->Init.ClockDivision = TIM_CLOCKDIVISION_DIV1;
    HAL_TIM_PWM_Init(htim);
}

static void pwm_channel(TIM_HandleTypeDef *htim, uint32_t channel, uint32_t pulse)
{
    TIM_OC_InitTypeDef oc = { 0 };
    oc.OCMode = TIM_OCMODE_PWM1;
    oc.Pulse = pulse;
    oc.OCPolarity = TIM_OCPOLARITY_HIGH;
    HAL_TIM_PWM_ConfigChannel(htim, &oc, channel);
}

/* --- Application ------------------------------------------------------------------------- */

static uint32_t read_pot(void)
{
    uint32_t raw = 0;
    HAL_ADC_Start(&hadc1);
    if (HAL_ADC_PollForConversion(&hadc1, 10) == HAL_OK) {
        raw = HAL_ADC_GetValue(&hadc1);
    }
    HAL_ADC_Stop(&hadc1);
    return raw;
}

static int16_t be16(const uint8_t *p)
{
    return (int16_t)(((uint16_t)p[0] << 8) | p[1]);
}

/* LED RGB : canaux du mode, intensité 0..255 (TIM3 à 1 kHz, 1000 pas). */
static void set_rgb(unsigned mode, uint8_t level)
{
    uint32_t duty = (uint32_t)level * 1000u / 255u;
    __HAL_TIM_SET_COMPARE(&htim3, TIM_CHANNEL_1, (mode & 1u) ? duty : 0u);
    __HAL_TIM_SET_COMPARE(&htim3, TIM_CHANNEL_2, (mode & 2u) ? duty : 0u);
    __HAL_TIM_SET_COMPARE(&htim3, TIM_CHANNEL_3, (mode & 4u) ? duty : 0u);
}

/* Bip : TIM2 à 1 MHz, période déduite de la fréquence, rapport cyclique 50 %. */
static void buzzer(uint32_t freq_hz)
{
    if (freq_hz == 0u) {
        __HAL_TIM_SET_COMPARE(&htim2, TIM_CHANNEL_3, 0);
        return;
    }
    uint32_t period = 1000000u / freq_hz;
    __HAL_TIM_SET_AUTORELOAD(&htim2, period - 1u);
    __HAL_TIM_SET_COMPARE(&htim2, TIM_CHANNEL_3, period / 2u);
}

int main(void)
{
    HAL_Init();
    SystemClock_Config();
    MX_GPIO_Init();
    MX_USART2_UART_Init();
    MX_ADC1_Init();
    MX_I2C1_Init();
    MX_SPI3_Init();
    pwm_timer_init(&htim1, TIM1, 0, 104); /* ruban : 800 kHz */
    pwm_channel(&htim1, TIM_CHANNEL_1, 0);
    HAL_TIM_MspPostInit(&htim1);
    pwm_timer_init(&htim2, TIM2, 83, 999); /* buzzer : 1 MHz, muet */
    pwm_channel(&htim2, TIM_CHANNEL_3, 0);
    HAL_TIM_MspPostInit(&htim2);
    pwm_timer_init(&htim3, TIM3, 83, 999); /* LED RGB : 1 kHz */
    pwm_channel(&htim3, TIM_CHANNEL_1, 0);
    pwm_channel(&htim3, TIM_CHANNEL_2, 0);
    pwm_channel(&htim3, TIM_CHANNEL_3, 0);
    HAL_TIM_MspPostInit(&htim3);
    pwm_timer_init(&htim4, TIM4, 83, 19999); /* servo : 50 Hz */
    pwm_channel(&htim4, TIM_CHANNEL_1, 1500);
    HAL_TIM_MspPostInit(&htim4);
    HAL_TIM_PWM_Start(&htim2, TIM_CHANNEL_3);
    HAL_TIM_PWM_Start(&htim3, TIM_CHANNEL_1);
    HAL_TIM_PWM_Start(&htim3, TIM_CHANNEL_2);
    HAL_TIM_PWM_Start(&htim3, TIM_CHANNEL_3);
    HAL_TIM_PWM_Start(&htim4, TIM_CHANNEL_1);

    /* Identifiants des trois esclaves I2C et de l'écran SPI. */
    uint8_t v = 0;
    if (HAL_I2C_Mem_Read(&hi2c1, MPU_ADDR, 0x75, I2C_MEMADD_SIZE_8BIT, &v, 1, 100) == HAL_OK) {
        PRINT("mpu:0x%02X\r\n", v);
    } else {
        PRINT("mpu:absent\r\n");
    }
    v = 0x00; /* PWR_MGMT_1 : réveil ; plages par défaut (±2 g) */
    HAL_I2C_Mem_Write(&hi2c1, MPU_ADDR, 0x6B, I2C_MEMADD_SIZE_8BIT, &v, 1, 100);
    if (HAL_I2C_Mem_Read(&hi2c1, JOKER_ADDR, 0x00, I2C_MEMADD_SIZE_8BIT, &v, 1, 100) == HAL_OK) {
        PRINT("joker:%u\r\n", v);
    } else {
        PRINT("joker:absent\r\n");
    }
    if (HAL_I2C_IsDeviceReady(&hi2c1, OLED_ADDR, 1, 10) == HAL_OK) {
        oled_init();
        PRINT("oled:pret\r\n");
    } else {
        PRINT("oled:absent\r\n");
    }
    tft_init();
    PRINT("tft:0x%04X\r\n", (unsigned)tft_read_id());

    unsigned mode = 1;
    uint8_t slider = 128;
    set_rgb(mode, slider);
    tft_background(mode);

    int pressed = 0, redraw = 1;
    uint32_t beep_until = 0, step = 0;
    uint16_t bx = (uint16_t)(TFT_W / 2u - BUBBLE / 2u), by = (uint16_t)(40u + (TFT_H - 40u) / 2u - BUBBLE / 2u);
    long ax = 0, ay = 0;

    for (uint32_t tick = 0;; ++tick) {
        uint32_t now = HAL_GetTick();

        /* Potentiomètre -> servo (1000 à 2000 µs) et hauteur du bip (400 à 2000 Hz). */
        uint32_t raw = read_pot();
        uint32_t pulse_us = 1000u + (raw * 1000u + 2047u) / 4095u;
        __HAL_TIM_SET_COMPARE(&htim4, TIM_CHANNEL_1, pulse_us);
        uint32_t tone_hz = 400u + raw * 1600u / 4095u;

        /* Bouton actif bas : un appui = mode suivant (1 à 7) et bip de 150 ms. */
        int now_pressed = HAL_GPIO_ReadPin(BTN_PORT, BTN_PIN) == GPIO_PIN_RESET;
        if (now_pressed && !pressed) {
            mode = mode % 7u + 1u;
            set_rgb(mode, slider);
            tft_background(mode);
            redraw = 1;
            buzzer(tone_hz);
            beep_until = now + 150u;
            PRINT("mode:%u,bip:%lu\r\n", mode, (unsigned long)tone_hz);
        }
        pressed = now_pressed;
        if (beep_until != 0u && (int32_t)(now - beep_until) >= 0) {
            buzzer(0);
            beep_until = 0;
        }

        /* Battement de cœur de la LED rouge. */
        if (tick % 25u == 0u) {
            HAL_GPIO_TogglePin(LED_PORT, LED_PIN);
        }

        /* Ruban : une image toutes les 60 ms. */
        if (tick % 3u == 0u) {
            strip_step(step++, mode);
        }

        /* Capteurs et écrans : toutes les 100 ms. */
        if (tick % 5u == 0u) {
            uint8_t d[6];
            if (HAL_I2C_Mem_Read(&hi2c1, MPU_ADDR, 0x3B, I2C_MEMADD_SIZE_8BIT, d, sizeof d, 100) == HAL_OK) {
                ax = (long)be16(&d[0]) * 1000L / 16384L;
                ay = (long)be16(&d[2]) * 1000L / 16384L;
            }
            if (HAL_I2C_Mem_Read(&hi2c1, JOKER_ADDR, 0x20, I2C_MEMADD_SIZE_8BIT, &slider, 1, 100) == HAL_OK) {
                set_rgb(mode, slider);
            }

            memset(oled, 0, sizeof oled);
            char t[24];
            oled_text(40, 0, "Prebench");
            snprintf(t, sizeof t, "mode %u", mode);
            oled_text(0, 2, t);
            snprintf(t, sizeof t, "pot %lu", (unsigned long)raw);
            oled_text(64, 2, t);
            snprintf(t, sizeof t, "ax %ld", ax);
            oled_text(0, 4, t);
            snprintf(t, sizeof t, "ay %ld", ay);
            oled_text(64, 4, t);
            snprintf(t, sizeof t, "joker %u", slider);
            oled_text(0, 6, t);
            oled_show();

            /* Bulle de niveau : ±1 g couvre la demi-largeur utile. */
            long cx = (long)(TFT_W / 2u) + ax * (long)(TFT_W / 2u - BUBBLE) / 1000L;
            long cy = (long)(40u + (TFT_H - 40u) / 2u) + ay * (long)((TFT_H - 40u) / 2u - BUBBLE) / 1000L;
            uint16_t nx = (uint16_t)(cx - (long)(BUBBLE / 2u)), ny = (uint16_t)(cy - (long)(BUBBLE / 2u));
            if (nx != bx || ny != by || redraw) {
                tft_fill(bx, by, BUBBLE, BUBBLE, BLACK);
                bx = nx;
                by = ny;
                tft_fill(bx, by, BUBBLE, BUBBLE, (uint16_t)(mode_rgb565(mode) | 0x8410u));
                redraw = 0;
            }

            PRINT("pot:%lu,angle:%lu,ax:%ld,ay:%ld,joker:%u,mode:%u\r\n", (unsigned long)raw,
                  (unsigned long)((pulse_us - 1000u) * 180u / 1000u), ax, ay, slider, mode);
        }
        HAL_Delay(20);
    }
}
